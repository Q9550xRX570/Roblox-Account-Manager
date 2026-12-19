//! Dense `egui_extras::TableBuilder` account view with search, group/tag chips,
//! status badges, inline alias/notes editing, multi-select checkboxes, and context actions.
//!
//! Security invariant: `.ROBLOSECURITY` cookies and auth tickets are NEVER rendered in table
//! cells, tooltips, or debug UI.

use egui::{Align, Button, Layout, RichText, TextEdit, Ui, Window};
use egui_extras::{Column, TableBuilder};
use ram_core::AccountId;

use crate::platform::now_unix_secs;
use crate::state::{
    ActiveModal, AppState, EditAccountForm, GroupFilter, SortColumn, SortDirection, StatusNotice,
    presence_label,
};
use crate::theme::{TABLE_HEADER_HEIGHT, ThemePalette};

/// Actions returned from the account view to be handled by the app shell.
#[derive(Debug, Default)]
pub struct AccountsActions {
    pub save_requested: bool,
    pub copy_text: Option<String>,
}

/// Render the search/filter bar, dense account table, and account-scoped modals.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> AccountsActions {
    let mut actions = AccountsActions::default();

    show_filter_toolbar(ui, state, palette);
    ui.add_space(4.0);
    show_group_and_tag_chips(ui, state, palette);
    ui.add_space(6.0);
    show_table(ui, state, palette, &mut actions);

    show_edit_modal(ui, state, palette, &mut actions);
    show_delete_confirm_modal(ui, state, palette, &mut actions);
    show_new_group_modal(ui, state, palette, &mut actions);

    actions
}

fn show_filter_toolbar(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [260.0, 26.0],
            TextEdit::singleline(&mut state.filter.search)
                .hint_text("Search username, ID, alias, notes, tag..."),
        );

        if state.filter.has_active_filters() && ui.button("Clear filters").clicked() {
            state.filter.clear_filters();
        }

        ui.separator();

        let total = state.payload.as_ref().map_or(0, |p| p.accounts.len());
        let visible = state.visible_account_indices().len();
        let selected = state.selected.len();

        ui.label(
            RichText::new(format!("{visible}/{total} shown"))
                .color(palette.text_secondary)
                .small(),
        );
        if selected > 0 {
            ui.label(
                RichText::new(format!("• {selected} selected"))
                    .color(palette.accent)
                    .small(),
            );
            if ui
                .button(RichText::new("Delete selected").color(palette.status_error))
                .clicked()
            {
                let ids: Vec<AccountId> = state.selected.iter().cloned().collect();
                state.active_modal = ActiveModal::ConfirmDelete(ids);
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(state.density.label()).clicked() {
                state.density = state.density.toggle();
            }
            if ui.button("+ Group").clicked() {
                state.active_modal = ActiveModal::NewGroup {
                    name: String::new(),
                    error: None,
                };
            }
        });
    });
}

fn show_group_and_tag_chips(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    let groups = state
        .payload
        .as_ref()
        .map(|p| p.groups.clone())
        .unwrap_or_default();
    let tags = state.all_tags();

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Groups:").color(palette.text_muted).small());
        let all_selected = state.filter.group == GroupFilter::All;
        if ui.selectable_label(all_selected, "All").clicked() {
            state.filter.group = GroupFilter::All;
        }
        let ungrouped_selected = state.filter.group == GroupFilter::Ungrouped;
        if ui
            .selectable_label(ungrouped_selected, "Ungrouped")
            .clicked()
        {
            state.filter.group = GroupFilter::Ungrouped;
        }
        for group in &groups {
            let is_sel = matches!(&state.filter.group, GroupFilter::Group(id) if id == &group.id);
            if ui.selectable_label(is_sel, &group.name).clicked() {
                state.filter.group = if is_sel {
                    GroupFilter::All
                } else {
                    GroupFilter::Group(group.id.clone())
                };
            }
        }
    });

    if !tags.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Tags:").color(palette.text_muted).small());
            for tag in tags {
                let is_sel = state.filter.tags.contains(&tag);
                let label = format!("#{}", tag.as_str());
                if ui.selectable_label(is_sel, label).clicked() {
                    state.filter.toggle_tag(tag);
                }
            }
        });
    }
}

fn sort_header_text(
    label: &str,
    col: SortColumn,
    active: SortColumn,
    dir: SortDirection,
) -> String {
    if col == active {
        match dir {
            SortDirection::Asc => format!("{label} ▲"),
            SortDirection::Desc => format!("{label} ▼"),
        }
    } else {
        label.to_owned()
    }
}

fn show_table(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut AccountsActions,
) {
    let visible_indices = state.visible_account_indices();
    let total_accounts = state.payload.as_ref().map_or(0, |p| p.accounts.len());

    if total_accounts == 0 {
        palette.card_frame().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(
                    RichText::new("No accounts in vault yet")
                        .strong()
                        .color(palette.text_primary),
                );
                ui.label(
                    RichText::new(
                        "Click \"+ Import\" in the top bar to add and validate a cookie.",
                    )
                    .color(palette.text_secondary)
                    .small(),
                );
                ui.add_space(10.0);
                let btn = Button::new(RichText::new("+ Import Account").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui.add(btn).clicked() {
                    state.import_form.outcomes.clear();
                    state.active_modal = ActiveModal::Import;
                }
                ui.add_space(20.0);
            });
        });
        return;
    }

    if visible_indices.is_empty() {
        palette.card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("No accounts match the active filters.")
                        .color(palette.text_secondary),
                );
                if ui.button("Clear filters").clicked() {
                    state.filter.clear_filters();
                }
            });
        });
        return;
    }

    let groups_snapshot = state
        .payload
        .as_ref()
        .map(|p| p.groups.clone())
        .unwrap_or_default();

    let all_visible_selected = state.payload.as_ref().is_some_and(|p| {
        !visible_indices.is_empty()
            && visible_indices
                .iter()
                .all(|&idx| state.selected.contains(&p.accounts[idx].id))
    });

    let mut pending_edit: Option<EditAccountForm> = None;
    let mut pending_delete: Option<AccountId> = None;
    let mut inline_dirty = false;
    let was_dirty = state.dirty;
    let mut toggle_all_clicked = false;
    let row_height = state.density.row_height();
    let active_sort = state.filter.sort_by;
    let active_dir = state.filter.sort_dir;

    let mut header_click: Option<SortColumn> = None;

    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(28.0))
        .column(Column::initial(150.0).at_least(110.0).clip(true))
        .column(Column::initial(105.0).at_least(85.0).clip(true))
        .column(Column::initial(92.0).at_least(78.0))
        .column(Column::initial(95.0).at_least(70.0).clip(true))
        .column(Column::initial(130.0).at_least(80.0).clip(true))
        .column(Column::initial(135.0).at_least(90.0))
        .column(Column::remainder().at_least(140.0))
        .column(Column::exact(54.0))
        .header(TABLE_HEADER_HEIGHT, |mut header| {
            header.col(|ui| {
                let mut checked = all_visible_selected;
                if ui.checkbox(&mut checked, "").changed() {
                    toggle_all_clicked = true;
                }
            });
            header.col(|ui| {
                let text =
                    sort_header_text("Account", SortColumn::Username, active_sort, active_dir);
                if ui.button(RichText::new(text).strong().small()).clicked() {
                    header_click = Some(SortColumn::Username);
                }
            });
            header.col(|ui| {
                let text = sort_header_text("User ID", SortColumn::UserId, active_sort, active_dir);
                if ui.button(RichText::new(text).strong().small()).clicked() {
                    header_click = Some(SortColumn::UserId);
                }
            });
            header.col(|ui| {
                let text = sort_header_text("Status", SortColumn::Status, active_sort, active_dir);
                if ui.button(RichText::new(text).strong().small()).clicked() {
                    header_click = Some(SortColumn::Status);
                }
            });
            header.col(|ui| {
                let text = sort_header_text("Group", SortColumn::Group, active_sort, active_dir);
                if ui.button(RichText::new(text).strong().small()).clicked() {
                    header_click = Some(SortColumn::Group);
                }
            });
            header.col(|ui| {
                ui.label(RichText::new("Tags").strong().small());
            });
            header.col(|ui| {
                let text = sort_header_text("Alias", SortColumn::Alias, active_sort, active_dir);
                if ui.button(RichText::new(text).strong().small()).clicked() {
                    header_click = Some(SortColumn::Alias);
                }
            });
            header.col(|ui| {
                ui.label(RichText::new("Notes").strong().small());
            });
            header.col(|ui| {
                ui.label(RichText::new("Act").strong().small());
            });
        })
        .body(|body| {
            let Some(payload) = state.payload.as_mut() else {
                return;
            };
            body.rows(row_height, visible_indices.len(), |mut row| {
                let acc_idx = visible_indices[row.index()];
                let account = &mut payload.accounts[acc_idx];
                let id_clone = account.id.clone();
                let user_id = account.user_id;
                let username_clone = account.username.clone();
                let display_name = account.display_name.clone();
                let group_label = account
                    .group_id
                    .as_deref()
                    .and_then(|gid| groups_snapshot.iter().find(|g| g.id == gid))
                    .map(|g| g.name.as_str());
                let badge_color = palette.presence_color(&account.presence);
                let badge_text = presence_label(&account.presence);

                // Checkbox
                row.col(|ui| {
                    let mut checked = state.selected.contains(&id_clone);
                    if ui.checkbox(&mut checked, "").changed() {
                        if checked {
                            state.selected.insert(id_clone.clone());
                        } else {
                            state.selected.remove(&id_clone);
                        }
                    }
                });

                // Account username (with context menu)
                let (_, acct_resp) = row.col(|ui| {
                    let primary = display_name
                        .as_deref()
                        .filter(|d| !d.is_empty() && *d != username_clone)
                        .map_or_else(
                            || format!("@{username_clone}"),
                            |d| format!("{d} (@{username_clone})"),
                        );
                    ui.label(RichText::new(primary).color(palette.text_primary).small());
                });
                acct_resp.context_menu(|ui| {
                    if ui.button("Copy UserId").clicked() {
                        actions.copy_text = Some(user_id.to_string());
                        ui.close();
                    }
                    if ui.button("Edit").clicked() {
                        pending_edit = Some(EditAccountForm::from_account(account));
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(RichText::new("Delete").color(palette.status_error))
                        .clicked()
                    {
                        pending_delete = Some(id_clone.clone());
                        ui.close();
                    }
                });

                // User ID
                row.col(|ui| {
                    ui.label(
                        RichText::new(user_id.to_string())
                            .monospace()
                            .color(palette.text_secondary)
                            .small(),
                    );
                });

                // Presence status pill badge
                row.col(|ui| {
                    palette.pill_frame(badge_color).show(ui, |ui| {
                        ui.label(RichText::new(badge_text).color(badge_color).small());
                    });
                });

                // Group
                row.col(|ui| {
                    if let Some(name) = group_label {
                        ui.label(RichText::new(name).color(palette.text_secondary).small());
                    } else {
                        ui.label(RichText::new("—").color(palette.text_muted).small());
                    }
                });

                // Tags
                row.col(|ui| {
                    if account.tags.is_empty() {
                        ui.label(RichText::new("—").color(palette.text_muted).small());
                    } else {
                        let summary = account
                            .tags
                            .iter()
                            .map(|t| format!("#{}", t.as_str()))
                            .collect::<Vec<_>>()
                            .join(" ");
                        ui.label(RichText::new(summary).color(palette.accent).small());
                    }
                });

                // Inline alias editing
                row.col(|ui| {
                    let mut buf = account.alias.clone().unwrap_or_default();
                    let resp = ui.add_sized(
                        [ui.available_width(), (row_height - 6.0).max(20.0)],
                        TextEdit::singleline(&mut buf)
                            .id_salt(("alias", &id_clone))
                            .hint_text("alias..."),
                    );
                    if resp.changed() {
                        account.alias = if buf.is_empty() { None } else { Some(buf) };
                        account.updated_at_unix = now_unix_secs();
                        inline_dirty = true;
                    }
                    if resp.lost_focus() && (inline_dirty || was_dirty) {
                        if let Some(a) = &mut account.alias {
                            let trimmed = a.trim().to_owned();
                            account.alias = if trimmed.is_empty() {
                                None
                            } else {
                                Some(trimmed)
                            };
                        }
                        actions.save_requested = true;
                    }
                });

                // Inline notes editing
                row.col(|ui| {
                    let resp = ui.add_sized(
                        [ui.available_width(), (row_height - 6.0).max(20.0)],
                        TextEdit::singleline(&mut account.notes)
                            .id_salt(("notes", &id_clone))
                            .hint_text("notes..."),
                    );
                    if resp.changed() {
                        account.updated_at_unix = now_unix_secs();
                        inline_dirty = true;
                    }
                    if resp.lost_focus() && (inline_dirty || was_dirty) {
                        actions.save_requested = true;
                    }
                });

                // Compact row actions menu
                row.col(|ui| {
                    ui.menu_button("•••", |ui| {
                        if ui.button("Copy UserId").clicked() {
                            actions.copy_text = Some(user_id.to_string());
                            ui.close();
                        }
                        if ui.button("Edit").clicked() {
                            pending_edit = Some(EditAccountForm::from_account(account));
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .button(RichText::new("Delete").color(palette.status_error))
                            .clicked()
                        {
                            pending_delete = Some(id_clone.clone());
                            ui.close();
                        }
                    });
                });
            });
        });

    if let Some(col) = header_click {
        state.filter.click_column(col);
    }
    if toggle_all_clicked {
        state.toggle_select_all_visible();
    }
    if inline_dirty {
        state.dirty = true;
    }
    if let Some(edit) = pending_edit {
        state.active_modal = ActiveModal::EditAccount(edit);
    }
    if let Some(id) = pending_delete {
        state.active_modal = ActiveModal::ConfirmDelete(vec![id]);
    }
}

fn show_edit_modal(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut AccountsActions,
) {
    if !matches!(state.active_modal, ActiveModal::EditAccount(_)) {
        return;
    }
    let groups = state
        .payload
        .as_ref()
        .map(|p| p.groups.clone())
        .unwrap_or_default();

    let mut open = true;
    let mut save_edit: Option<EditAccountForm> = None;
    let mut cancel = false;

    Window::new("Edit Account")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            let ActiveModal::EditAccount(form) = &mut state.active_modal else {
                return;
            };
            ui.set_width(380.0);
            ui.label(
                RichText::new(format!("@{} (User ID: {})", form.username, form.user_id))
                    .strong()
                    .color(palette.text_primary),
            );
            ui.label(
                RichText::new("Cookie: [REDACTED — stored encrypted in vault]")
                    .color(palette.text_muted)
                    .small(),
            );
            ui.add_space(6.0);

            ui.label(RichText::new("Alias").color(palette.text_secondary).small());
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut form.alias).hint_text("Optional friendly name"),
            );

            ui.add_space(4.0);
            ui.label(RichText::new("Group").color(palette.text_secondary).small());
            let selected_group_name = form
                .group_id
                .as_deref()
                .and_then(|gid| groups.iter().find(|g| g.id == gid))
                .map_or("Ungrouped", |g| g.name.as_str());
            egui::ComboBox::from_id_salt("edit_account_group")
                .width(ui.available_width())
                .selected_text(selected_group_name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut form.group_id, None, "Ungrouped");
                    for g in &groups {
                        ui.selectable_value(&mut form.group_id, Some(g.id.clone()), &g.name);
                    }
                });

            ui.add_space(4.0);
            ui.label(
                RichText::new("Tags (comma-separated)")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut form.tags_input).hint_text("main, trade, alt"),
            );

            ui.add_space(4.0);
            ui.label(RichText::new("Notes").color(palette.text_secondary).small());
            ui.add_sized(
                [ui.available_width(), 64.0],
                TextEdit::multiline(&mut form.notes).hint_text("Optional notes..."),
            );

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Save").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui.add(btn).clicked() {
                    save_edit = Some(form.clone());
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if let Some(edit) = save_edit {
        if state.apply_account_edit(&edit, now_unix_secs()) {
            actions.save_requested = true;
            state.notice = Some(StatusNotice::success("Account updated."));
        }
        state.active_modal = ActiveModal::None;
    } else if !open || cancel {
        state.active_modal = ActiveModal::None;
    }
}

fn show_delete_confirm_modal(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut AccountsActions,
) {
    let ids = match &state.active_modal {
        ActiveModal::ConfirmDelete(ids) => ids.clone(),
        _ => return,
    };

    let mut open = true;
    let mut confirmed = false;
    let mut cancel = false;

    Window::new("Confirm Delete")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            let msg = if ids.len() == 1 {
                "Delete this account from the encrypted vault? Its stored cookie will be zeroized and removed."
                    .to_owned()
            } else {
                format!(
                    "Delete {} selected accounts from the encrypted vault? Their stored cookies will be zeroized and removed.",
                    ids.len()
                )
            };
            ui.label(RichText::new(msg).color(palette.text_primary));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Delete").color(egui::Color32::WHITE))
                    .fill(palette.status_error);
                if ui.add(btn).clicked() {
                    confirmed = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if confirmed {
        let removed = state.delete_accounts(&ids);
        if removed > 0 {
            actions.save_requested = true;
            state.notice = Some(StatusNotice::info(format!(
                "Removed {removed} account(s) from vault."
            )));
        }
        state.active_modal = ActiveModal::None;
    } else if !open || cancel {
        state.active_modal = ActiveModal::None;
    }
}

fn show_new_group_modal(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut AccountsActions,
) {
    if !matches!(state.active_modal, ActiveModal::NewGroup { .. }) {
        return;
    }
    let mut open = true;
    let mut cancel = false;
    let mut created_name: Option<String> = None;

    Window::new("New Account Group")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            let ActiveModal::NewGroup { name, error } = &mut state.active_modal else {
                return;
            };
            ui.set_width(300.0);
            ui.label(
                RichText::new("Group name")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(name).hint_text("e.g. Mains, Trading, Testing"),
            );
            if let Some(err) = error {
                ui.label(
                    RichText::new(err.as_str())
                        .color(palette.status_error)
                        .small(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Create").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui.add(btn).clicked() {
                    created_name = Some(name.clone());
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if let Some(raw_name) = created_name {
        match state.create_group(&raw_name) {
            Ok(group) => {
                actions.save_requested = true;
                state.notice = Some(StatusNotice::success(format!(
                    "Created group \"{}\".",
                    group.name
                )));
                state.active_modal = ActiveModal::None;
            }
            Err(msg) => {
                if let ActiveModal::NewGroup { error, .. } = &mut state.active_modal {
                    *error = Some(msg.to_owned());
                }
            }
        }
    } else if !open || cancel {
        state.active_modal = ActiveModal::None;
    }
}
