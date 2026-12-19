//! High-density flat Account List view matching Evanovar's Roblox Account Manager aesthetic:
//! sharp `0px` panels, `28px` rows with `22x22` circular avatars, `150ms`-debounced search,
//! `20px` group pill tabs, press-and-hold drag-and-drop reordering, split `Add Account` button,
//! plus matching Multi Roblox, Window Tiling, and monospace Console views.
//!
//! Security invariant: `.ROBLOSECURITY` cookies and auth tickets are NEVER rendered in lists,
//! logs, tooltips, or debug UI.

use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Button, Color32, CornerRadius, DragValue, FontId, Frame, Id, Key, Layout,
    Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
    Window,
};
use ram_core::{AccountId, PresenceState, ProtectorMode};

use crate::icons::{self, Icon};
use crate::platform::{now_unix_secs, open_browser_login};
use crate::state::{
    ALL_TILE_LAYOUTS, ActiveModal, AppState, EditAccountForm, GroupFilter, ImportMode,
    MonitorTarget, MultiInstanceStatus, StatusNotice, VaultStage, presence_label,
    protector_badge_label, protector_mode_summary, tile_layout_label,
};
use crate::theme::{
    BADGE_HARDWARE_ENCRYPTED, BADGE_PASSWORD_ENCRYPTED, FONT_BADGE, FONT_BODY, FONT_MICRO,
    FONT_SECTION_HEADER, FONT_SUB, FONT_TITLE_BAR, GROUP_BAR_HEIGHT, ROUNDING_CONTROL,
    ROUNDING_DRAG_PILL, ThemePalette,
};
use crate::worker::WorkerCommand;

/// Actions returned from account-related views to be handled by the app shell.
#[derive(Debug, Default)]
pub struct AccountsActions {
    pub save_requested: bool,
    pub copy_text: Option<String>,
    pub commands: Vec<WorkerCommand>,
}

/// Persistent transient drag state for account row reordering (stored in `egui` temp memory).
#[derive(Debug, Clone, Default)]
struct AccountDragState {
    press_pos: Option<Pos2>,
    press_time: Option<Instant>,
    source_ids: Vec<AccountId>,
    lead_label: String,
    active: bool,
}

/// Render the center Account List panel (`10px` padding, `8px` spacing).
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> AccountsActions {
    let mut actions = AccountsActions::default();

    // Header row: "Account List" (13px bold) + encryption status badge (8px bold)
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Account List")
                .strong()
                .size(FONT_SECTION_HEADER)
                .color(palette.text),
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let VaultStage::Unlocked { mode } = state.stage {
                let badge_color = match mode {
                    ProtectorMode::Dpapi => BADGE_HARDWARE_ENCRYPTED,
                    ProtectorMode::Password => BADGE_PASSWORD_ENCRYPTED,
                };
                let resp = ui.label(
                    RichText::new(protector_badge_label(mode))
                        .strong()
                        .size(FONT_BADGE)
                        .color(badge_color),
                );
                resp.on_hover_text(protector_mode_summary(mode));
            }
        });
    });

    ui.add_space(6.0);

    // Search input with clear button, 150ms debounce, and Esc to clear
    let search_buf_id = Id::unique("account_search_input_buf");
    let mut search_draft: String = ui
        .ctx()
        .data_mut(|d| d.get_temp::<String>(search_buf_id))
        .unwrap_or_else(|| state.filter.search.clone());
    // Sync external clears (e.g. Clear button) back into the draft box
    if state.search_debounce_deadline.is_none() && search_draft != state.filter.search {
        search_draft = state.filter.search.clone();
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let has_text = !search_draft.is_empty();
        let clear_w = if has_text { 22.0 } else { 0.0 };
        let input_w =
            (ui.available_width() - clear_w - if has_text { 4.0 } else { 0.0 }).max(100.0);

        let search_resp = ui.add_sized(
            [input_w, 24.0],
            TextEdit::singleline(&mut search_draft)
                .margin(Margin::symmetric(6, 4))
                .font(FontId::proportional(FONT_BODY))
                .hint_text("Search accounts (Ctrl+F)"),
        );
        if state.focus_search_requested {
            search_resp.request_focus();
            state.focus_search_requested = false;
        }
        if search_resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            search_draft.clear();
            state.filter.search.clear();
            state.search_debounce_deadline = None;
        } else if search_resp.changed() {
            state.search_debounce_deadline = Some(Instant::now() + Duration::from_millis(150));
        }

        if has_text
            && icons::matte_button(
                ui,
                Vec2::new(22.0, 24.0),
                palette.input,
                palette.select,
                palette.line,
                palette.hover,
                Some(Icon::Close),
                palette.muted,
                "",
                palette.text,
                FONT_BODY,
                false,
                true,
                ROUNDING_CONTROL,
            )
            .on_hover_text("Clear search (Esc)")
            .clicked()
        {
            search_draft.clear();
            state.filter.search.clear();
            state.search_debounce_deadline = None;
        }
    });

    if let Some(deadline) = state.search_debounce_deadline {
        let now = Instant::now();
        if now >= deadline {
            state.filter.search = search_draft.clone();
            state.search_debounce_deadline = None;
        } else {
            ui.ctx()
                .request_repaint_after(deadline.saturating_duration_since(now));
        }
    }
    ui.ctx()
        .data_mut(|d| d.insert_temp(search_buf_id, search_draft));

    ui.add_space(6.0);

    // Group Tab Bar (28px fixed height, horizontal scroll, 4px spacing, 20px pills with 3px radius)
    show_group_tabs(ui, state, palette);

    ui.add_space(6.0);

    // Reserve bottom bar height (28px split button + 8px gap)
    let footer_height = 38.0;
    let list_height = (ui.available_height() - footer_height).max(120.0);
    show_account_list_box(ui, state, palette, list_height, &mut actions);

    ui.add_space(8.0);

    // Bottom action bar: expanding "Add Account" split button + fixed 86px "Remove"
    show_bottom_bar(ui, state, palette);

    // Modals attached to Accounts view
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

    ui.allocate_ui(egui::vec2(ui.available_width(), GROUP_BAR_HEIGHT), |ui| {
        ScrollArea::horizontal()
            .id_salt("group_tabs_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.set_min_height(GROUP_BAR_HEIGHT - 2.0);

                    if icons::group_pill_tab(
                        ui,
                        "All",
                        state.filter.group == GroupFilter::All,
                        palette,
                    )
                    .clicked()
                    {
                        state.filter.group = GroupFilter::All;
                    }

                    for group in &groups {
                        let active = state.filter.group == GroupFilter::Group(group.id.clone());
                        if icons::group_pill_tab(ui, &group.name, active, palette).clicked() {
                            state.filter.group = GroupFilter::Group(group.id.clone());
                        }
                    }

                    let (plus_rect, plus_resp) =
                        ui.allocate_exact_size(Vec2::new(22.0, 20.0), Sense::click());
                    if plus_resp.hovered() {
                        ui.painter()
                            .rect_filled(plus_rect, CornerRadius::same(3), palette.raised);
                        ui.painter().rect_stroke(
                            plus_rect,
                            CornerRadius::same(3),
                            Stroke::new(1.0, palette.hover),
                            StrokeKind::Inside,
                        );
                    }
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(plus_rect.center(), Vec2::splat(12.0)),
                        Icon::Plus,
                        if plus_resp.hovered() {
                            palette.text
                        } else {
                            palette.muted
                        },
                    );
                    if plus_resp.on_hover_text("Create group").clicked() {
                        state.active_modal = ActiveModal::NewGroup {
                            name: String::new(),
                            error: None,
                        };
                    }

                    if state.filter.has_active_filters()
                        && icons::group_pill_tab(ui, "Clear", false, palette).clicked()
                    {
                        state.filter.clear_filters();
                        state.search_debounce_deadline = None;
                    }
                });
            });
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
    let can_reorder = !state.filter.has_active_filters();

    let drag_id = Id::unique("ram_account_drag_state");
    let mut drag_state: AccountDragState = ui
        .ctx()
        .data_mut(|d| d.get_temp(drag_id))
        .unwrap_or_default();

    let list_frame = Frame::new()
        .fill(palette.input)
        .stroke(Stroke::new(1.0, palette.line))
        .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
        .inner_margin(Margin::same(2));

    let mut pending_toggle: Option<(AccountId, bool)> = None;
    let mut pending_edit: Option<EditAccountForm> = None;
    let mut pending_delete: Option<AccountId> = None;
    let mut pending_drop_slot: Option<(Vec<AccountId>, usize)> = None;

    list_frame.show(ui, |ui| {
        ui.set_min_height(list_height);
        ui.set_max_height(list_height);
        ui.set_width(ui.available_width());

        if visible_indices.is_empty() {
            ui.centered_and_justified(|ui| {
                let msg = if total == 0 {
                    "No accounts yet.\nClick \"Add Account\" below to open Roblox login in your browser."
                } else {
                    "No accounts match your current search or group filter."
                };
                ui.label(RichText::new(msg).color(palette.muted).size(FONT_BODY));
            });
            return;
        }

        if rate_limited {
            ui.label(
                RichText::new(format!(
                    "Rate-limited by Roblox (HTTP 429). Retrying in ~{rate_rem}s."
                ))
                .color(palette.status_warning)
                .size(FONT_SUB),
            );
        }

        let pointer_pos = ui.input(|i| i.pointer.interact_pos());
        let pointer_down = ui.input(|i| i.pointer.primary_down());
        let pointer_released = ui.input(|i| i.pointer.primary_released());

        let mut row_rects: Vec<(usize, Rect)> = Vec::with_capacity(visible_indices.len());

        ScrollArea::vertical()
            .id_salt("account_rows_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let Some(payload) = &state.payload else {
                    return;
                };

                for &idx in &visible_indices {
                    let acc = &payload.accounts[idx];
                    let is_selected = state.selected.contains(&acc.id);
                    let presence_color = palette.presence_color(&acc.presence);
                    let row_h = 28.0;

                    let (row_rect, resp) =
                        ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click_and_drag());
                    row_rects.push((idx, row_rect));

                    let bg = if is_selected {
                        palette.select
                    } else if resp.hovered() {
                        palette.raised
                    } else {
                        Color32::TRANSPARENT
                    };
                    if bg.a() > 0 {
                        ui.painter()
                            .rect_filled(row_rect, ROUNDING_CONTROL, bg);
                    }
                    if is_selected {
                        ui.painter().rect_stroke(
                            row_rect,
                            ROUNDING_CONTROL,
                            Stroke::new(1.0, palette.accent),
                            StrokeKind::Inside,
                        );
                    }

                    // 22x22 circular avatar + optional online dot
                    let avatar_center = egui::pos2(row_rect.left() + 15.0, row_rect.center().y);
                    ui.painter()
                        .circle_filled(avatar_center, 11.0, palette.select);
                    let initial = acc
                        .username
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_ascii_uppercase()
                        .to_string();
                    ui.painter().text(
                        avatar_center,
                        Align2::CENTER_CENTER,
                        initial,
                        FontId::proportional(10.0),
                        palette.text,
                    );
                    if !matches!(
                        acc.presence,
                        PresenceState::Offline | PresenceState::Invisible
                    ) {
                        let dot_pos = egui::pos2(avatar_center.x + 8.0, avatar_center.y + 8.0);
                        ui.painter().circle_filled(dot_pos, 3.5, presence_color);
                    }

                    // Username (11px TEXT) + optional "|" + alias/note (11px semibold NOTE)
                    let mut x = row_rect.left() + 32.0;
                    let name_galley = ui.painter().layout_no_wrap(
                        acc.username.clone(),
                        FontId::proportional(FONT_BODY),
                        palette.text,
                    );
                    let name_w = name_galley.size().x;
                    ui.painter().galley(
                        egui::pos2(x, row_rect.center().y - name_galley.size().y * 0.5),
                        name_galley,
                        palette.text,
                    );
                    x += name_w + 6.0;

                    if let Some(alias) = acc.alias.as_deref().filter(|s| !s.trim().is_empty()) {
                        let sep_g = ui.painter().layout_no_wrap(
                            "|".to_owned(),
                            FontId::proportional(FONT_BODY),
                            palette.muted,
                        );
                        let sep_w = sep_g.size().x;
                        ui.painter().galley(
                            egui::pos2(x, row_rect.center().y - sep_g.size().y * 0.5),
                            sep_g,
                            palette.muted,
                        );
                        x += sep_w + 6.0;

                        let note_g = ui.painter().layout_no_wrap(
                            alias.to_owned(),
                            FontId::proportional(FONT_BODY),
                            palette.note,
                        );
                        ui.painter().galley(
                            egui::pos2(x, row_rect.center().y - note_g.size().y * 0.5),
                            note_g,
                            palette.note,
                        );
                    }

                    // Right side: concise presence status (10px)
                    let status_text = match &acc.presence {
                        PresenceState::InGame {
                            last_location: Some(loc),
                            ..
                        } if !loc.is_empty() => loc.clone(),
                        other => presence_label(other).to_owned(),
                    };
                    ui.painter().text(
                        egui::pos2(row_rect.right() - 6.0, row_rect.center().y),
                        Align2::RIGHT_CENTER,
                        status_text,
                        FontId::proportional(FONT_SUB),
                        presence_color,
                    );

                    // Press-and-hold (200ms, 8px slop) drag initialization
                    if can_reorder && resp.is_pointer_button_down_on() && drag_state.source_ids.is_empty() {
                        drag_state.press_pos = pointer_pos;
                        drag_state.press_time = Some(now);
                        if is_selected && state.selected.len() > 1 {
                            drag_state.source_ids = payload
                                .accounts
                                .iter()
                                .filter(|a| state.selected.contains(&a.id))
                                .map(|a| a.id.clone())
                                .collect();
                        } else {
                            drag_state.source_ids = vec![acc.id.clone()];
                        }
                        drag_state.lead_label = acc.username.clone();
                    }

                    if resp.clicked() && !drag_state.active {
                        let multi =
                            ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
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
                        ui.separator();
                        if ui
                            .button(RichText::new("Remove").color(palette.status_error))
                            .clicked()
                        {
                            pending_delete = Some(id_for_menu.clone());
                            ui.close();
                        }
                    });
                }

                // Active drag detection & floating 6px-radius pill + 2px ACCENT insertion line
                if can_reorder && !drag_state.source_ids.is_empty() && pointer_down {
                    let held_long_enough = drag_state
                        .press_time
                        .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_millis(200));
                    let moved_enough = match (drag_state.press_pos, pointer_pos) {
                        (Some(start), Some(cur)) => start.distance(cur) >= 8.0,
                        _ => false,
                    };
                    if held_long_enough || moved_enough {
                        drag_state.active = true;
                        ui.ctx().request_repaint();
                    }
                    if drag_state.active
                        && let Some(cur) = pointer_pos
                    {
                        // Determine insertion slot and draw 2px ACCENT line
                        let mut line_y = row_rects.last().map_or(0.0, |(_, r)| r.bottom());
                        for (acc_idx, rect) in &row_rects {
                            if cur.y < rect.center().y {
                                line_y = rect.top();
                                let _ = acc_idx;
                                break;
                            }
                        }
                        if let Some((_, first_r)) = row_rects.first() {
                            ui.painter().line_segment(
                                [Pos2::new(first_r.left(), line_y), Pos2::new(first_r.right(), line_y)],
                                Stroke::new(2.0, palette.accent),
                            );
                        }

                        let pill_text = if drag_state.source_ids.len() > 1 {
                            format!(
                                "{}  +{} more",
                                drag_state.lead_label,
                                drag_state.source_ids.len() - 1
                            )
                        } else {
                            drag_state.lead_label.clone()
                        };
                        egui::Area::new(Id::unique("ram_account_drag_pill"))
                            .order(Order::Tooltip)
                            .fixed_pos(cur + Vec2::new(12.0, 8.0))
                            .interactable(false)
                            .show(ui.ctx(), |ui| {
                                Frame::new()
                                    .fill(palette.pressed)
                                    .stroke(Stroke::new(1.0, palette.hover))
                                    .corner_radius(CornerRadius::same(ROUNDING_DRAG_PILL))
                                    .inner_margin(Margin::symmetric(8, 4))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(pill_text)
                                                .size(FONT_BODY)
                                                .color(palette.text),
                                        );
                                    });
                            });
                    }
                }

                if pointer_released && !drag_state.source_ids.is_empty() {
                    if drag_state.active
                        && let Some(cur) = pointer_pos
                    {
                        let mut insert_before = row_rects
                            .last()
                            .map_or(0, |(acc_idx, _)| acc_idx + 1);
                        for &(acc_idx, rect) in &row_rects {
                            if cur.y < rect.center().y {
                                insert_before = acc_idx;
                                break;
                            }
                        }
                        pending_drop_slot = Some((drag_state.source_ids.clone(), insert_before));
                    }
                    drag_state = AccountDragState::default();
                }
            });
    });

    ui.ctx().data_mut(|d| d.insert_temp(drag_id, drag_state));

    if let Some((ids, insert_before)) = pending_drop_slot
        && state.reorder_accounts_to_slot(&ids, insert_before)
    {
        actions.save_requested = true;
    }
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
}

fn show_bottom_bar(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    let selected_count = state.selected.len();
    let total_w = ui.available_width();
    let remove_w = 86.0;
    let spacing = 6.0;
    let add_w = (total_w - remove_w - spacing).max(120.0);
    let smooth = state.ui_prefs.smooth_animations;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;

        let (add_resp, drop_resp) = icons::split_button(
            ui,
            add_w,
            28.0,
            palette,
            false,
            Some(Icon::Plus),
            "Add Account",
            true,
            smooth,
            "add_account_split",
        );
        if add_resp
            .on_hover_text("Opens Roblox login using your preferred browser mode (Settings > Misc)")
            .clicked()
        {
            let kind = state.ui_prefs.preferred_browser.to_kind();
            match open_browser_login(kind, &state.data_dir) {
                Ok(msg) => {
                    state.notice = Some(StatusNotice::info(msg.clone()));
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

        egui::Popup::menu(&drop_resp).show(|ui| {
            ui.set_min_width(175.0);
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
                if ui.button(RichText::new(label).size(FONT_BODY)).clicked() {
                    match open_browser_login(kind, &state.data_dir) {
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
            if ui
                .button(RichText::new("Paste Single Cookie").size(FONT_BODY))
                .clicked()
            {
                state.import_form.mode = ImportMode::Single;
                state.import_form.outcomes.clear();
                state.active_modal = ActiveModal::Import;
                ui.close();
            }
            if ui
                .button(RichText::new("Bulk Import Cookies").size(FONT_BODY))
                .clicked()
            {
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
            palette.text
        } else {
            palette.muted
        };
        let remove_resp = icons::matte_button(
            ui,
            Vec2::new(remove_w, 28.0),
            palette.input,
            palette.select,
            palette.line,
            palette.hover,
            Some(Icon::Trash),
            if selected_count > 0 {
                palette.muted
            } else {
                palette.line
            },
            &remove_label,
            remove_fg,
            FONT_BODY,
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

/// Render the Multi Roblox view (benign mutex only — no Handle64/process handles).
pub fn show_multi_roblox_tab(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> AccountsActions {
    let mut actions = AccountsActions::default();

    let (status_label, status_color) = match &state.multi_instance_status {
        MultiInstanceStatus::Active => ("Status: Running (Default)", palette.status_online),
        MultiInstanceStatus::AlreadyRunning => ("Status: Already Running", palette.status_warning),
        MultiInstanceStatus::Unavailable(_) => ("Status: Unavailable", palette.status_error),
        MultiInstanceStatus::Acquiring => ("Status: Starting...", palette.accent_text),
        MultiInstanceStatus::Disabled => ("Status: Disabled", palette.status_error),
    };

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Multi Roblox")
                .strong()
                .size(FONT_SECTION_HEADER)
                .color(palette.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(status_label)
                    .size(FONT_SUB)
                    .color(status_color),
            );
        });
    });

    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Allows running multiple Roblox clients simultaneously by holding the benign ROBLOX_singletonMutex before Roblox launches. Zero memory reading, zero injection, and zero Handle64 handle closing.",
        )
        .size(FONT_SUB)
        .color(palette.muted),
    );
    ui.add_space(8.0);

    if let Some(payload) = &mut state.payload {
        let mut enabled = payload.settings.multi_instance_enabled;
        if icons::sharp_checkbox(
            ui,
            &mut enabled,
            "Enable Multi Roblox",
            palette,
            true,
            FONT_TITLE_BAR,
        )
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
                .size(FONT_SUB),
        );
    }
    if matches!(
        state.multi_instance_status,
        MultiInstanceStatus::AlreadyRunning
    ) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "Close any already-running Roblox windows, then toggle this option off and back on.",
            )
            .color(palette.status_warning)
            .size(FONT_SUB),
        );
    }

    actions
}

/// Render the Window Tiling view using strict allowlisted Win32 APIs.
pub fn show_tiling_tab(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> AccountsActions {
    let mut actions = AccountsActions::default();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Window Tiling")
                .strong()
                .size(FONT_SECTION_HEADER)
                .color(palette.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let text = match (state.tiling.window_count, &state.tiling.window_error) {
                (Some(n), _) => format!("Detected: {n} window(s)"),
                (None, Some(_)) => "Scan unavailable".to_owned(),
                (None, None) => "Click Scan to detect".to_owned(),
            };
            ui.label(RichText::new(text).size(FONT_MICRO).color(palette.muted));
        });
    });

    ui.add_space(8.0);
    palette.group_box_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if ui
                .add_sized(
                    [110.0, 26.0],
                    Button::new(RichText::new("Scan Windows").size(FONT_BODY)),
                )
                .clicked()
            {
                actions.commands.push(WorkerCommand::RefreshRobloxWindows);
            }
            if let Some(err) = &state.tiling.window_error {
                ui.label(
                    RichText::new(err)
                        .size(FONT_SUB)
                        .color(palette.status_error),
                );
            }
        });

        ui.add_space(8.0);
        icons::section_kicker(ui, "LAYOUT", palette);
        ui.horizontal_wrapped(|ui| {
            for layout in ALL_TILE_LAYOUTS {
                if icons::sharp_radio(
                    ui,
                    state.tiling.layout == layout,
                    tile_layout_label(layout),
                    palette,
                )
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

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_sized(
                [100.0, 22.0],
                egui::Label::new(
                    RichText::new("Window Gap:")
                        .size(FONT_BODY)
                        .color(palette.muted),
                ),
            );
            if ui
                .add_sized(
                    [72.0, 24.0],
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

        ui.horizontal(|ui| {
            ui.add_sized(
                [100.0, 22.0],
                egui::Label::new(
                    RichText::new("Monitor:")
                        .size(FONT_BODY)
                        .color(palette.muted),
                ),
            );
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
            ui.horizontal(|ui| {
                ui.label(RichText::new("X:").color(palette.muted).size(FONT_SUB));
                ui.add_sized(
                    [70.0, 24.0],
                    TextEdit::singleline(&mut state.tiling.custom_x_input),
                );
                ui.label(RichText::new("Y:").color(palette.muted).size(FONT_SUB));
                ui.add_sized(
                    [70.0, 24.0],
                    TextEdit::singleline(&mut state.tiling.custom_y_input),
                );
            });
        }

        ui.add_space(10.0);
        if icons::matte_button(
            ui,
            Vec2::new(190.0, 28.0),
            palette.select,
            palette.hover,
            palette.line,
            palette.accent,
            Some(Icon::Grid),
            palette.text,
            "Arrange Roblox Windows",
            palette.text,
            FONT_TITLE_BAR,
            false,
            !state.tiling.busy,
            ROUNDING_CONTROL,
        )
        .clicked()
        {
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
            ui.add_space(6.0);
            ui.label(
                RichText::new(&status.message)
                    .color(palette.notice_color(status.kind))
                    .size(FONT_SUB),
            );
        }
    });

    actions
}

/// Render the read-only, redacted monospace Console activity log tab.
pub fn show_console_tab(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Console")
                .strong()
                .size(FONT_SECTION_HEADER)
                .color(palette.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_sized(
                    [80.0, 24.0],
                    Button::new(RichText::new("Clear Log").size(FONT_BODY)),
                )
                .clicked()
            {
                state.activity_log.clear();
            }
        });
    });
    ui.label(
        RichText::new(
            "Redacted activity log — cookies, passwords, and auth tickets are never logged.",
        )
        .color(palette.muted)
        .size(FONT_SUB),
    );
    ui.add_space(6.0);

    let frame = Frame::new()
        .fill(palette.input)
        .stroke(Stroke::new(1.0, palette.line))
        .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
        .inner_margin(Margin::same(8));

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(ui.available_height().max(200.0));

        if state.activity_log.is_empty() {
            ui.label(
                RichText::new("No events recorded yet.")
                    .color(palette.muted)
                    .monospace()
                    .size(FONT_BODY),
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
                                .color(palette.muted)
                                .monospace()
                                .size(FONT_SUB),
                        );
                        ui.label(
                            RichText::new(&entry.message)
                                .color(palette.notice_color(entry.kind))
                                .monospace()
                                .size(FONT_SUB),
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
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            let ActiveModal::EditAccount(form) = &mut state.active_modal else {
                return;
            };
            ui.set_width(360.0);
            ui.label(
                RichText::new(format!("@{} (User ID: {})", form.username, form.user_id))
                    .strong()
                    .size(FONT_BODY)
                    .color(palette.text),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Label / Alias")
                    .color(palette.muted)
                    .size(FONT_SUB),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut form.alias).hint_text("e.g. Main, Alt, Trading"),
            );
            ui.label(RichText::new("Group").color(palette.muted).size(FONT_SUB));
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
            ui.label(
                RichText::new("Tags (comma-separated)")
                    .color(palette.muted)
                    .size(FONT_SUB),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut form.tags_input).hint_text("main, trade, alt"),
            );
            ui.label(RichText::new("Note").color(palette.muted).size(FONT_SUB));
            ui.add_sized(
                [ui.available_width(), 64.0],
                TextEdit::multiline(&mut form.notes).hint_text("Optional note..."),
            );
            ui.add_space(6.0);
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
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(320.0);
            let msg = if ids.len() == 1 {
                "Remove this account from your encrypted list?".to_owned()
            } else {
                format!(
                    "Remove {} selected accounts from your encrypted list?",
                    ids.len()
                )
            };
            ui.label(RichText::new(msg).size(FONT_BODY).color(palette.text));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Remove").color(palette.on_danger))
                    .fill(palette.danger_surface)
                    .stroke(Stroke::new(1.0, palette.status_error));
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
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            let ActiveModal::NewGroup { name, error } = &mut state.active_modal else {
                return;
            };
            ui.set_width(300.0);
            ui.label(
                RichText::new("Group name")
                    .color(palette.muted)
                    .size(FONT_SUB),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(name).hint_text("e.g. Mains, Alt, Trading"),
            );
            if let Some(err) = error {
                ui.label(
                    RichText::new(err.as_str())
                        .color(palette.status_error)
                        .size(FONT_SUB),
                );
            }
            ui.add_space(6.0);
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
