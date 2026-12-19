//! Clean Account List view inspired by the 3-column desktop dashboard layout, plus dedicated
//! sidebar tab views for Multi Roblox, Window Tiling, and the redacted Console log.
//!
//! Security invariant: `.ROBLOSECURITY` cookies and auth tickets are NEVER rendered in lists,
//! logs, tooltips, or debug UI.

use std::time::Instant;

use egui::{
    Align, Button, Color32, CornerRadius, DragValue, Frame, Layout, Margin, RichText, ScrollArea,
    Stroke, TextEdit, Ui, Window,
};
use ram_core::{AccountId, PresenceState, ProtectorMode};

use crate::platform::{now_unix_secs, open_roblox_login_browser};
use crate::state::{
    ALL_TILE_LAYOUTS, ActiveModal, AppState, EditAccountForm, GroupFilter, ImportMode,
    MonitorTarget, MultiInstanceStatus, StatusNotice, VaultStage, presence_label,
    protector_badge_label, protector_mode_summary, tile_layout_label,
};
use crate::theme::{ROUNDING_CARD, ROUNDING_CONTROL, ThemePalette};
use crate::worker::WorkerCommand;

/// Actions returned from account-related views to be handled by the app shell.
#[derive(Debug, Default)]
pub struct AccountsActions {
    pub save_requested: bool,
    pub copy_text: Option<String>,
    pub commands: Vec<WorkerCommand>,
}

/// Render the center Account List panel (header, search, group tabs, account rows, bottom bar).
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> AccountsActions {
    let mut actions = AccountsActions::default();

    // Header row: "Account List" + "[WINDOWS ENCRYPTED]" / "[PASSWORD ENCRYPTED]"
    ui.horizontal(|ui| {
        ui.heading(
            RichText::new("Account List")
                .strong()
                .size(18.0)
                .color(palette.text_primary),
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let VaultStage::Unlocked { mode } = state.stage {
                let badge_color = match mode {
                    ProtectorMode::Dpapi => palette.status_online,
                    ProtectorMode::Password => palette.accent,
                };
                let resp = ui.label(
                    RichText::new(protector_badge_label(mode))
                        .monospace()
                        .strong()
                        .size(11.5)
                        .color(badge_color),
                );
                resp.on_hover_text(protector_mode_summary(mode));
            }
        });
    });

    ui.add_space(6.0);

    // Full-width search bar (Ctrl+F focus)
    let search_resp = ui.add_sized(
        [ui.available_width(), 32.0],
        TextEdit::singleline(&mut state.filter.search)
            .margin(Margin::symmetric(10, 7))
            .hint_text("Search accounts (Ctrl+F)"),
    );
    if state.focus_search_requested {
        search_resp.request_focus();
        state.focus_search_requested = false;
    }

    ui.add_space(6.0);

    // Group filter tabs: [All] [Group...] [+]
    show_group_tabs(ui, state, palette);

    ui.add_space(6.0);

    // Reserve space for the bottom "+ Add Account | v | Remove" bar
    let footer_height = 42.0;
    let list_height = (ui.available_height() - footer_height).max(160.0);

    show_account_list_box(ui, state, palette, list_height, &mut actions);

    ui.add_space(8.0);

    // Bottom action bar: "+ Add Account" + dropdown arrow + "Remove"
    show_bottom_bar(ui, state, palette);

    // Modals attached to Accounts tab
    show_edit_modal(ui, state, palette, &mut actions);
    show_delete_confirm_modal(ui, state, palette, &mut actions);
    show_new_group_modal(ui, state, palette, &mut actions);

    actions
}

fn show_group_tabs(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    let groups = state
        .payload
        .as_ref()
        .map(|p| p.groups.clone())
        .unwrap_or_default();

    ui.horizontal_wrapped(|ui| {
        let all_active = state.filter.group == GroupFilter::All;
        let all_btn = Button::new(RichText::new("All").small().color(if all_active {
            palette.text_primary
        } else {
            palette.text_secondary
        }))
        .fill(if all_active {
            palette.bg_raised
        } else {
            Color32::TRANSPARENT
        })
        .stroke(Stroke::new(
            1.0,
            if all_active {
                palette.border_strong
            } else {
                Color32::TRANSPARENT
            },
        ))
        .corner_radius(CornerRadius::same(3));
        if ui.add(all_btn).clicked() {
            state.filter.group = GroupFilter::All;
        }

        for group in &groups {
            let active = state.filter.group == GroupFilter::Group(group.id.clone());
            let btn = Button::new(RichText::new(&group.name).small().color(if active {
                palette.text_primary
            } else {
                palette.text_secondary
            }))
            .fill(if active {
                palette.bg_raised
            } else {
                Color32::TRANSPARENT
            })
            .stroke(Stroke::new(
                1.0,
                if active {
                    palette.border_strong
                } else {
                    Color32::TRANSPARENT
                },
            ))
            .corner_radius(CornerRadius::same(3));
            if ui.add(btn).clicked() {
                state.filter.group = GroupFilter::Group(group.id.clone());
            }
        }

        let add_btn = Button::new(RichText::new("+").small().color(palette.text_secondary))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(3));
        if ui.add(add_btn).on_hover_text("Create group").clicked() {
            state.active_modal = ActiveModal::NewGroup {
                name: String::new(),
                error: None,
            };
        }

        if state.filter.has_active_filters()
            && ui
                .small_button(RichText::new("Clear").color(palette.text_muted))
                .clicked()
        {
            state.filter.clear_filters();
        }
    });
}

fn show_account_list_box(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    list_height: f32,
    actions: &mut AccountsActions,
) {
    let visible_indices = state.visible_account_indices();
    let total = state.payload.as_ref().map_or(0, |p| p.accounts.len());
    let now = Instant::now();
    let rate_limited = state.presence.is_rate_limited(now);
    let rate_rem = state.presence.remaining_rate_limit_secs(now);

    let list_frame = Frame::new()
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(1.0, palette.border_subtle))
        .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
        .inner_margin(Margin::same(4));

    list_frame.show(ui, |ui| {
        ui.set_min_height(list_height);
        ui.set_max_height(list_height);
        ui.set_width(ui.available_width());

        if visible_indices.is_empty() {
            ui.centered_and_justified(|ui| {
                let msg = if total == 0 {
                    "No accounts yet.\nClick \"+ Add Account\" below to open Roblox login in your browser."
                } else {
                    "No accounts match your current search or group filter."
                };
                ui.label(RichText::new(msg).color(palette.text_muted).size(12.5));
            });
            return;
        }

        if rate_limited {
            ui.label(
                RichText::new(format!("Rate-limited by Roblox (HTTP 429). Retrying in ~{rate_rem}s."))
                    .color(palette.status_warning)
                    .small(),
            );
            ui.add_space(4.0);
        }

        let mut pending_toggle: Option<(AccountId, bool)> = None;
        let mut pending_edit: Option<EditAccountForm> = None;
        let mut pending_delete: Option<AccountId> = None;

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let Some(payload) = &state.payload else {
                    return;
                };

                for idx in visible_indices {
                    let acc = &payload.accounts[idx];
                    let is_selected = state.selected.contains(&acc.id);
                    let presence_color = palette.presence_color(&acc.presence);
                    let row_height = state.density.row_height().max(30.0);

                    let row_fill = if is_selected {
                        palette.bg_raised
                    } else {
                        Color32::TRANSPARENT
                    };

                    let row_frame = Frame::new()
                        .fill(row_fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
                        .inner_margin(Margin::symmetric(8, 3));

                    let resp = row_frame
                        .show(ui, |ui| {
                            ui.set_min_height(row_height - 6.0);
                            ui.horizontal(|ui| {
                                // Compact avatar circle with small corner presence dot
                                let initial = acc
                                    .username
                                    .chars()
                                    .next()
                                    .unwrap_or('?')
                                    .to_ascii_uppercase()
                                    .to_string();
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(22.0, 22.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(
                                    rect.center(),
                                    10.5,
                                    palette.bg_surface,
                                );
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    initial,
                                    egui::FontId::proportional(10.5),
                                    palette.text_primary,
                                );
                                if !matches!(
                                    acc.presence,
                                    PresenceState::Offline | PresenceState::Invisible
                                ) {
                                    let dot_pos =
                                        egui::pos2(rect.right() - 2.0, rect.bottom() - 2.0);
                                    ui.painter().circle_filled(dot_pos, 3.5, presence_color);
                                }

                                ui.add_space(4.0);

                                // Username + warm gold alias ("Account1 | Main")
                                ui.label(
                                    RichText::new(&acc.username)
                                        .color(palette.text_primary)
                                        .size(12.5),
                                );
                                if let Some(alias) =
                                    acc.alias.as_deref().filter(|s| !s.trim().is_empty())
                                {
                                    ui.label(
                                        RichText::new("|").color(palette.text_muted).size(12.0),
                                    );
                                    ui.label(
                                        RichText::new(alias)
                                            .color(palette.text_note)
                                            .strong()
                                            .size(12.0),
                                    );
                                }

                                // Right side: concise presence indicator
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let status_text = match &acc.presence {
                                        PresenceState::InGame {
                                            last_location: Some(loc),
                                            ..
                                        } if !loc.is_empty() => loc.clone(),
                                        other => presence_label(other).to_owned(),
                                    };
                                    ui.label(
                                        RichText::new(status_text)
                                            .color(presence_color)
                                            .small(),
                                    );
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());

                    if resp.clicked() {
                        let multi = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
                        pending_toggle = Some((acc.id.clone(), multi));
                    }

                    let id_for_menu = acc.id.clone();
                    let user_id_str = acc.user_id.to_string();
                    let edit_snapshot = EditAccountForm::from_account(acc);
                    resp.context_menu(|ui| {
                        if ui.button("Copy User ID").clicked() {
                            actions.copy_text = Some(user_id_str.clone());
                            ui.close();
                        }
                        if ui.button("Edit Note / Alias").clicked() {
                            pending_edit = Some(edit_snapshot.clone());
                            ui.close();
                        }
                        if ui
                            .button(RichText::new("Remove").color(palette.status_error))
                            .clicked()
                        {
                            pending_delete = Some(id_for_menu.clone());
                            ui.close();
                        }
                    });

                    ui.add_space(2.0);
                }
            });

        if let Some((clicked_id, multi)) = pending_toggle {
            if multi {
                if !state.selected.remove(&clicked_id) {
                    state.selected.insert(clicked_id);
                }
            } else {
                state.selected.clear();
                state.selected.insert(clicked_id);
            }
        }
        if let Some(edit) = pending_edit {
            state.active_modal = ActiveModal::EditAccount(edit);
        }
        if let Some(id) = pending_delete {
            state.active_modal = ActiveModal::ConfirmDelete(vec![id]);
        }
    });
}

fn show_bottom_bar(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    let selected_count = state.selected.len();
    let total_w = ui.available_width();
    let remove_w = 104.0;
    let menu_w = 28.0;
    let spacing = 6.0;
    let add_w = (total_w - remove_w - menu_w - spacing * 2.0).max(110.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;

        let add_resp = crate::icons::matte_button(
            ui,
            egui::vec2(add_w, 32.0),
            palette.bg_elevated,
            palette.bg_raised,
            palette.border_subtle,
            palette.border_strong,
            Some(crate::icons::Icon::Plus),
            palette.text_primary,
            "Add Account",
            palette.text_primary,
            12.0,
            false,
            true,
            ROUNDING_CONTROL,
        );
        if add_resp
            .on_hover_text(
                "Opens Roblox login in your default browser and lets you add the account safely",
            )
            .clicked()
        {
            match open_roblox_login_browser() {
                Ok(()) => {
                    let msg = "Opened https://www.roblox.com/login in your default browser.";
                    state.notice = Some(StatusNotice::info(msg));
                    state.log_activity(crate::state::NoticeKind::Info, msg, now_unix_secs());
                }
                Err(err) => {
                    state.notice = Some(StatusNotice::warning(err.clone()));
                    state.log_activity(crate::state::NoticeKind::Warning, err, now_unix_secs());
                }
            }
            state.import_form.mode = ImportMode::Single;
            state.import_form.outcomes.clear();
            state.active_modal = ActiveModal::Import;
        }

        let menu_resp = crate::icons::matte_button(
            ui,
            egui::vec2(menu_w, 32.0),
            palette.bg_elevated,
            palette.bg_raised,
            palette.border_subtle,
            palette.border_strong,
            Some(crate::icons::Icon::ChevronDown),
            palette.text_secondary,
            "",
            palette.text_secondary,
            11.0,
            false,
            true,
            ROUNDING_CONTROL,
        );
        egui::Popup::menu(&menu_resp).show(|ui| {
            for (kind, label) in [
                (crate::platform::BrowserKind::Chrome, "Open Isolated Chrome"),
                (
                    crate::platform::BrowserKind::Firefox,
                    "Open Isolated Firefox",
                ),
                (
                    crate::platform::BrowserKind::Default,
                    "Open Default Browser",
                ),
            ] {
                if ui.button(label).clicked() {
                    match crate::platform::open_browser_login(kind, &state.data_dir) {
                        Ok(msg) => {
                            state.notice = Some(StatusNotice::info(msg.clone()));
                            state.log_activity(
                                crate::state::NoticeKind::Info,
                                msg,
                                now_unix_secs(),
                            );
                        }
                        Err(err) => {
                            state.notice = Some(StatusNotice::warning(err.clone()));
                            state.log_activity(
                                crate::state::NoticeKind::Warning,
                                err,
                                now_unix_secs(),
                            );
                        }
                    }
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Paste Single Cookie").clicked() {
                state.import_form.mode = ImportMode::Single;
                state.import_form.outcomes.clear();
                state.active_modal = ActiveModal::Import;
                ui.close();
            }
            if ui.button("Bulk Import Cookies").clicked() {
                state.import_form.mode = ImportMode::Bulk;
                state.import_form.outcomes.clear();
                state.active_modal = ActiveModal::Import;
                ui.close();
            }
        });

        let remove_label = if selected_count > 1 {
            format!("Remove ({selected_count})")
        } else {
            "Remove".to_owned()
        };
        let remove_fg = if selected_count > 0 {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let remove_resp = crate::icons::matte_button(
            ui,
            egui::vec2(remove_w, 32.0),
            palette.bg_elevated,
            palette.bg_raised,
            palette.border_subtle,
            palette.border_strong,
            Some(crate::icons::Icon::Trash),
            remove_fg,
            &remove_label,
            remove_fg,
            12.0,
            false,
            selected_count > 0,
            ROUNDING_CONTROL,
        );
        if remove_resp.clicked() {
            let ids: Vec<AccountId> = state.selected.iter().cloned().collect();
            state.active_modal = ActiveModal::ConfirmDelete(ids);
        }
    });
}

/// Render the dedicated Multi Roblox sidebar tab.
pub fn show_multi_roblox_tab(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> AccountsActions {
    let mut actions = AccountsActions::default();

    ui.heading(
        RichText::new("Multi Roblox")
            .strong()
            .size(18.0)
            .color(palette.text_primary),
    );
    ui.add_space(8.0);

    palette.card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        let badge_color = match state.multi_instance_status {
            MultiInstanceStatus::Active => palette.status_online,
            MultiInstanceStatus::AlreadyRunning => palette.status_warning,
            MultiInstanceStatus::Unavailable(_) => palette.status_error,
            MultiInstanceStatus::Acquiring => palette.accent,
            MultiInstanceStatus::Disabled => palette.text_muted,
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Multi-Instance Mode")
                    .strong()
                    .color(palette.text_primary),
            );
            palette.pill_frame(badge_color).show(ui, |ui| {
                ui.label(
                    RichText::new(state.multi_instance_status.label())
                        .color(badge_color)
                        .small(),
                );
            });
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Allows opening multiple Roblox windows at the same time by holding the benign ROBLOX_singletonMutex before Roblox starts. Turn this on before launching your first Roblox window.",
            )
            .color(palette.text_secondary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Safety note: Zero memory reading, zero process injection, and zero anti-cheat tampering.",
            )
            .color(palette.text_muted)
            .small(),
        );

        ui.add_space(12.0);
        if let Some(payload) = &mut state.payload {
            let mut enabled = payload.settings.multi_instance_enabled;
            if ui
                .checkbox(&mut enabled, "Enable Multi-Instance Mode")
                .changed()
            {
                payload.settings.multi_instance_enabled = enabled;
                state.dirty = true;
                actions.save_requested = true;
                state.multi_instance_status = if enabled {
                    MultiInstanceStatus::Acquiring
                } else {
                    MultiInstanceStatus::Disabled
                };
                actions
                    .commands
                    .push(WorkerCommand::SetMultiInstance { enabled });
            }
        }

        if let MultiInstanceStatus::Unavailable(ref reason) = state.multi_instance_status {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Unavailable: {reason}"))
                    .color(palette.status_error)
                    .small(),
            );
        }
        if matches!(state.multi_instance_status, MultiInstanceStatus::AlreadyRunning) {
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Close any already-running Roblox windows, then toggle this option off and back on.",
                )
                .color(palette.status_warning)
                .small(),
            );
        }
    });

    actions
}

/// Render the dedicated Window Tiling sidebar tab.
pub fn show_tiling_tab(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> AccountsActions {
    let mut actions = AccountsActions::default();

    ui.heading(
        RichText::new("Window Tiling")
            .strong()
            .size(18.0)
            .color(palette.text_primary),
    );
    ui.add_space(8.0);

    palette.card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        let count_text = match (state.tiling.window_count, &state.tiling.window_error) {
            (Some(n), _) => format!("Detected Roblox windows: {n}"),
            (None, Some(err)) => format!("Window scan unavailable: {err}"),
            (None, None) => "Click Scan to count open Roblox windows.".to_owned(),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(count_text).color(palette.text_secondary));
            if ui.button("Scan Windows").clicked() {
                actions.commands.push(WorkerCommand::RefreshRobloxWindows);
            }
        });

        ui.add_space(10.0);
        ui.label(RichText::new("Layout").strong().color(palette.text_primary));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for layout in ALL_TILE_LAYOUTS {
                if ui
                    .selectable_label(state.tiling.layout == layout, tile_layout_label(layout))
                    .clicked()
                {
                    state.tiling.layout = layout;
                    if let Some(payload) = &mut state.payload
                        && payload.settings.default_tile_layout != layout
                    {
                        payload.settings.default_tile_layout = layout;
                        state.dirty = true;
                        actions.save_requested = true;
                    }
                }
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Gap between windows:").color(palette.text_secondary));
            if ui
                .add(
                    DragValue::new(&mut state.tiling.gap_px)
                        .range(0..=64)
                        .suffix(" px"),
                )
                .changed()
                && let Some(payload) = &mut state.payload
                && payload.settings.tile_gap_px != state.tiling.gap_px
            {
                payload.settings.tile_gap_px = state.tiling.gap_px;
                state.dirty = true;
                actions.save_requested = true;
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Monitor:").color(palette.text_secondary));
            egui::ComboBox::from_id_salt("tiling_tab_monitor")
                .selected_text(state.tiling.monitor_target.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut state.tiling.monitor_target,
                        MonitorTarget::Primary,
                        MonitorTarget::Primary.label(),
                    );
                    ui.selectable_value(
                        &mut state.tiling.monitor_target,
                        MonitorTarget::CustomPoint,
                        MonitorTarget::CustomPoint.label(),
                    );
                });
        });

        if state.tiling.monitor_target == MonitorTarget::CustomPoint {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("X:").color(palette.text_muted).small());
                ui.add_sized(
                    [72.0, 24.0],
                    TextEdit::singleline(&mut state.tiling.custom_x_input),
                );
                ui.label(RichText::new("Y:").color(palette.text_muted).small());
                ui.add_sized(
                    [72.0, 24.0],
                    TextEdit::singleline(&mut state.tiling.custom_y_input),
                );
            });
        }

        ui.add_space(12.0);
        let apply_btn = Button::new(
            RichText::new("Arrange Roblox Windows")
                .strong()
                .color(palette.on_accent()),
        )
        .fill(palette.accent);
        if ui.add_enabled(!state.tiling.busy, apply_btn).clicked() {
            match state.tiling.resolve_monitor_point() {
                Ok(monitor_point) => {
                    state.tiling.busy = true;
                    state.tiling.last_status = None;
                    actions.commands.push(WorkerCommand::TileRobloxWindows {
                        monitor_point,
                        layout: state.tiling.layout,
                        gap_px: state.tiling.gap_px,
                    });
                }
                Err(msg) => {
                    state.tiling.last_status = Some(StatusNotice::error(msg));
                }
            }
        }

        if let Some(status) = &state.tiling.last_status {
            ui.add_space(8.0);
            ui.label(
                RichText::new(&status.message)
                    .color(palette.notice_color(status.kind))
                    .small(),
            );
        }
    });

    actions
}

/// Render the read-only, redacted Console activity log tab.
pub fn show_console_tab(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    ui.horizontal(|ui| {
        ui.heading(
            RichText::new("Console")
                .strong()
                .size(18.0)
                .color(palette.text_primary),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Clear Log").clicked() {
                state.activity_log.clear();
            }
        });
    });
    ui.label(
        RichText::new("Activity log — cookies, passwords, and auth tickets are never logged.")
            .color(palette.text_muted)
            .small(),
    );
    ui.add_space(6.0);

    let frame = Frame::new()
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0, palette.border_subtle))
        .corner_radius(CornerRadius::same(ROUNDING_CARD))
        .inner_margin(Margin::same(10));

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(ui.available_height().max(200.0));

        if state.activity_log.is_empty() {
            ui.label(
                RichText::new("No events recorded yet.")
                    .color(palette.text_muted)
                    .monospace()
                    .small(),
            );
            return;
        }

        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in &state.activity_log {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("[{}]", entry.timestamp_unix))
                                .color(palette.text_muted)
                                .monospace()
                                .small(),
                        );
                        ui.label(
                            RichText::new(&entry.message)
                                .color(palette.notice_color(entry.kind))
                                .monospace()
                                .small(),
                        );
                    });
                }
            });
    });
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

    Window::new("Edit Note / Alias")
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
            ui.add_space(6.0);

            ui.label(
                RichText::new("Label / Alias")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 26.0],
                TextEdit::singleline(&mut form.alias).hint_text("e.g. Main, Alt, Trading"),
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
                [ui.available_width(), 26.0],
                TextEdit::singleline(&mut form.tags_input).hint_text("main, trade, alt"),
            );

            ui.add_space(4.0);
            ui.label(RichText::new("Note").color(palette.text_secondary).small());
            ui.add_sized(
                [ui.available_width(), 72.0],
                TextEdit::multiline(&mut form.notes).hint_text("Optional note for this account..."),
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
            state.log_activity(
                crate::state::NoticeKind::Success,
                "Account updated.",
                now_unix_secs(),
            );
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

    Window::new("Remove Account")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            let msg = if ids.len() == 1 {
                "Remove this account from your encrypted list?".to_owned()
            } else {
                format!(
                    "Remove {} selected accounts from your encrypted list?",
                    ids.len()
                )
            };
            ui.label(RichText::new(msg).color(palette.text_primary));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Remove").color(Color32::WHITE))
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
            let msg = format!("Removed {removed} account(s).");
            state.notice = Some(StatusNotice::info(msg.clone()));
            state.log_activity(crate::state::NoticeKind::Info, msg, now_unix_secs());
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

    Window::new("New Group")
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
                [ui.available_width(), 26.0],
                TextEdit::singleline(name).hint_text("e.g. Mains, Alt, Trading"),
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
                let msg = format!("Created group \"{}\".", group.name);
                state.notice = Some(StatusNotice::success(msg.clone()));
                state.log_activity(crate::state::NoticeKind::Success, msg, now_unix_secs());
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
