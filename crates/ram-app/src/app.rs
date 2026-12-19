//! `eframe::App` shell implementing the 3-column desktop dashboard layout:
//! Left Sidebar (navigation + Lock + Version) | Center Content | Right Actions Panel.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Button, CentralPanel, Color32, Context, CornerRadius, Frame, Key, Layout, Margin, Panel,
    RichText, ScrollArea, Stroke, TextEdit,
};
use ram_core::{KeyProtector, ThemeId};
use ram_roblox::RobloxClient;

use crate::platform::{
    default_backup_dir, default_backup_filename, launch_roblox_home, now_unix_secs,
};
use crate::state::{
    ActiveModal, AppState, EditAccountForm, MultiInstanceStatus, NavTab, NoticeKind, StatusNotice,
    VaultStage, protector_mode_label,
};
use crate::theme::{ROUNDING_CONTROL, ThemePalette, WINDOW_MARGIN, apply_theme};
use crate::views;
use crate::worker::{WorkerCommand, WorkerEvent, WorkerHandle};

/// Main desktop application state implementing [`eframe::App`].
pub struct RamApp {
    state: AppState,
    worker: WorkerHandle,
    applied_theme: Option<ThemeId>,
}

impl RamApp {
    /// Construct the application shell and spawn its background worker thread.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        data_dir: PathBuf,
        vault_path: PathBuf,
        dpapi_protector: Option<Arc<dyn KeyProtector>>,
        roblox_client: Option<RobloxClient>,
    ) -> Self {
        let dpapi_available = dpapi_protector.is_some();
        let default_export = default_backup_dir(&data_dir)
            .join(default_backup_filename(now_unix_secs()))
            .display()
            .to_string();

        let state = AppState::new(
            data_dir,
            vault_path.clone(),
            dpapi_available,
            default_export,
            Instant::now(),
        );

        let ctx = cc.egui_ctx.clone();
        let repaint = Arc::new(move || ctx.request_repaint());
        let worker = WorkerHandle::spawn(vault_path, dpapi_protector, roblox_client, repaint);
        worker.send(WorkerCommand::InspectVault);

        let initial_theme = state.current_theme();
        apply_theme(&cc.egui_ctx, initial_theme);

        Self {
            state,
            worker,
            applied_theme: Some(initial_theme),
        }
    }

    fn drain_worker_events(&mut self, now: Instant) {
        let unix_now = now_unix_secs();
        for event in self.worker.poll_events() {
            match event {
                WorkerEvent::VaultInspected {
                    exists,
                    mode,
                    error,
                } => {
                    if let Some(err) = error {
                        self.state.stage = VaultStage::Locked {
                            mode: ram_core::ProtectorMode::Password,
                        };
                        self.state.unlock_form.error = Some(err);
                    } else if !exists {
                        self.state.stage = VaultStage::FirstRun;
                    } else if let Some(m) = mode {
                        self.state.stage = VaultStage::Locked { mode: m };
                        if m == ram_core::ProtectorMode::Dpapi && self.state.dpapi_available {
                            self.state.unlock_form.submitting = true;
                            self.worker.send(WorkerCommand::UnlockVault {
                                mode: ram_core::ProtectorMode::Dpapi,
                                password: None,
                            });
                        }
                    }
                }
                WorkerEvent::VaultUnlocked { mode, payload } => {
                    let multi_enabled = payload.settings.multi_instance_enabled;
                    self.state.apply_unlock_success(mode, payload, now);
                    if multi_enabled {
                        self.state.multi_instance_status = MultiInstanceStatus::Acquiring;
                        self.worker
                            .send(WorkerCommand::SetMultiInstance { enabled: true });
                    }
                    let msg = format!("Vault unlocked ({}).", protector_mode_label(mode));
                    self.state.notice = Some(StatusNotice::success(msg.clone()));
                    self.state.log_activity(NoticeKind::Success, msg, unix_now);
                }
                WorkerEvent::VaultUnlockFailed { error } => {
                    self.state.unlock_form.submitting = false;
                    self.state.unlock_form.clear_secrets();
                    self.state.unlock_form.error = Some(error);
                }
                WorkerEvent::VaultSaved { error } => {
                    self.state.saving = false;
                    if let Some(err) = error {
                        self.state.dirty = true;
                        let msg = format!("Save failed: {err}");
                        self.state.notice = Some(StatusNotice::error(msg.clone()));
                        self.state.log_activity(NoticeKind::Error, msg, unix_now);
                    }
                }
                WorkerEvent::ImportFinished {
                    validated,
                    failures,
                    group_id,
                    tags,
                    single_alias,
                } => {
                    let outcomes = self.state.apply_import_results(
                        validated,
                        failures,
                        group_id,
                        tags,
                        single_alias,
                        unix_now,
                    );
                    let ok_count = outcomes.iter().filter(|o| o.result.is_ok()).count();
                    let err_count = outcomes.len().saturating_sub(ok_count);
                    if ok_count > 0 {
                        self.request_save();
                        let msg = format!("Added {ok_count} account(s) ({err_count} rejected).");
                        self.state.notice = Some(StatusNotice::success(msg.clone()));
                        self.state.log_activity(NoticeKind::Success, msg, unix_now);
                    } else {
                        let msg = format!("No accounts added ({err_count} rejected).");
                        self.state.notice = Some(StatusNotice::warning(msg.clone()));
                        self.state.log_activity(NoticeKind::Warning, msg, unix_now);
                    }
                }
                WorkerEvent::LaunchFinished { outcomes } => {
                    let (ok_count, err_count) = self.state.apply_launch_results(outcomes, unix_now);
                    if ok_count > 0 {
                        self.request_save();
                    }
                    if ok_count > 0 && err_count == 0 {
                        let msg = format!("Launched {ok_count} account(s).");
                        self.state.notice = Some(StatusNotice::success(msg.clone()));
                        self.state.log_activity(NoticeKind::Success, msg, unix_now);
                    } else if ok_count > 0 {
                        let msg = format!("Launched {ok_count} account(s), {err_count} failed.");
                        self.state.notice = Some(StatusNotice::warning(msg.clone()));
                        self.state.log_activity(NoticeKind::Warning, msg, unix_now);
                    } else if err_count > 0 {
                        let msg = format!("Launch failed for {err_count} account(s).");
                        self.state.notice = Some(StatusNotice::error(msg.clone()));
                        self.state.log_activity(NoticeKind::Error, msg, unix_now);
                    }
                }
                WorkerEvent::PresenceRefreshed {
                    presences,
                    headshots,
                    avatar_cache_len: _,
                    rate_limited_retry_ms,
                    error,
                    updated_at_unix,
                } => {
                    let is_rate_limited = rate_limited_retry_ms.is_some();
                    let err_copy = error.clone();
                    self.state.apply_presence_results(
                        presences,
                        headshots,
                        rate_limited_retry_ms,
                        error,
                        updated_at_unix,
                        now,
                    );
                    if is_rate_limited {
                        let secs = self.state.presence.remaining_rate_limit_secs(now);
                        let msg = format!(
                            "Roblox rate-limited refresh (HTTP 429). Retrying in ~{secs}s."
                        );
                        self.state.notice = Some(StatusNotice::warning(msg.clone()));
                        self.state.log_activity(NoticeKind::Warning, msg, unix_now);
                    } else if let Some(err) = err_copy {
                        let msg = format!("Refresh: {err}");
                        self.state.notice = Some(StatusNotice::warning(msg.clone()));
                        self.state.log_activity(NoticeKind::Warning, msg, unix_now);
                    } else {
                        self.state.log_activity(
                            NoticeKind::Info,
                            "Refreshed account list.",
                            unix_now,
                        );
                    }
                }
                WorkerEvent::MultiInstanceStatusChanged { status } => {
                    match &status {
                        MultiInstanceStatus::AlreadyRunning => {
                            let msg = "Multi-Instance unavailable: close Roblox first.";
                            self.state.notice = Some(StatusNotice::warning(msg));
                            self.state.log_activity(NoticeKind::Warning, msg, unix_now);
                        }
                        MultiInstanceStatus::Unavailable(err) => {
                            let msg = format!("Multi-Instance unavailable: {err}");
                            self.state.notice = Some(StatusNotice::warning(msg.clone()));
                            self.state.log_activity(NoticeKind::Warning, msg, unix_now);
                        }
                        MultiInstanceStatus::Active => {
                            self.state.log_activity(
                                NoticeKind::Success,
                                "Multi-Instance mode active.",
                                unix_now,
                            );
                        }
                        MultiInstanceStatus::Disabled | MultiInstanceStatus::Acquiring => {}
                    }
                    self.state.multi_instance_status = status;
                }
                WorkerEvent::RobloxWindowsCounted { count, error } => {
                    self.state.tiling.window_count = count;
                    self.state.tiling.window_error = error;
                }
                WorkerEvent::WindowsTiled {
                    tiled_count,
                    layout,
                    error,
                } => {
                    self.state.tiling.busy = false;
                    if let Some(err) = error {
                        let msg = format!("Tiling failed: {err}");
                        self.state.tiling.last_status = Some(StatusNotice::error(msg.clone()));
                        self.state.notice = Some(StatusNotice::error(msg.clone()));
                        self.state.log_activity(NoticeKind::Error, msg, unix_now);
                    } else {
                        self.state.tiling.window_count = Some(tiled_count);
                        self.state.tiling.window_error = None;
                        let msg = format!(
                            "Arranged {tiled_count} window(s) ({}).",
                            crate::state::tile_layout_label(layout)
                        );
                        self.state.tiling.last_status = Some(StatusNotice::success(msg.clone()));
                        self.state.notice = Some(StatusNotice::success(msg.clone()));
                        self.state.log_activity(NoticeKind::Success, msg, unix_now);
                    }
                }
                WorkerEvent::ModeMigrated { new_mode } => {
                    self.state.stage = VaultStage::Unlocked { mode: new_mode };
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    let msg = format!(
                        "Account lock updated to {}.",
                        protector_mode_label(new_mode)
                    );
                    self.state.settings_form.feedback = Some(StatusNotice::success(msg.clone()));
                    self.state.log_activity(NoticeKind::Success, msg, unix_now);
                }
                WorkerEvent::ModeMigrationFailed { error } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    self.state.settings_form.feedback = Some(StatusNotice::error(error));
                }
                WorkerEvent::BackupExported { path } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    let msg = format!("Backup exported to {}.", path.display());
                    self.state.settings_form.feedback = Some(StatusNotice::success(msg.clone()));
                    self.state.log_activity(NoticeKind::Success, msg, unix_now);
                }
                WorkerEvent::BackupExportFailed { error } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    self.state.settings_form.feedback = Some(StatusNotice::error(error));
                }
                WorkerEvent::BackupImported { payload, replace } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    if replace {
                        let count = payload.accounts.len();
                        self.state.replace_backup_payload(payload);
                        self.state.settings_form.feedback = Some(StatusNotice::success(format!(
                            "Replaced account list with backup ({count} accounts)."
                        )));
                    } else {
                        let (added, updated) = self.state.merge_backup_payload(payload);
                        self.state.settings_form.feedback = Some(StatusNotice::success(format!(
                            "Merged backup: {added} added, {updated} updated."
                        )));
                    }
                    self.request_save();
                }
                WorkerEvent::BackupImportFailed { error } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    if let ActiveModal::RestoreBackup(form) = &mut self.state.active_modal {
                        form.submitting = false;
                        form.clear_secrets();
                        form.error = Some(error);
                    } else {
                        self.state.settings_form.feedback = Some(StatusNotice::error(error));
                    }
                }
                WorkerEvent::ShutdownComplete => {}
            }
        }
    }

    fn request_save(&mut self) {
        if let Some(payload) = self.state.payload.clone() {
            self.state.saving = true;
            self.state.dirty = false;
            self.worker.send(WorkerCommand::SavePayload { payload });
        }
    }

    fn lock_now(&mut self) {
        if self.state.dirty {
            self.request_save();
        }
        self.worker.send(WorkerCommand::LockVault);
        self.state.lock();
    }

    fn sync_theme(&mut self, ctx: &Context) {
        let desired = self.state.current_theme();
        if self.applied_theme != Some(desired) {
            apply_theme(ctx, desired);
            self.applied_theme = Some(desired);
        }
    }

    fn track_idle(&mut self, ctx: &Context, now: Instant) {
        let had_activity = ctx.input(|i| {
            !i.events.is_empty()
                || i.pointer.any_pressed()
                || i.pointer.any_down()
                || i.pointer.delta().length_sq() > 0.0
        });
        if had_activity {
            self.state.idle.record_activity(now);
        }

        if self.state.check_auto_lock(now) {
            self.worker.send(WorkerCommand::LockVault);
            return;
        }

        if let (VaultStage::Unlocked { .. }, Some(payload)) =
            (&self.state.stage, &self.state.payload)
            && let Some(remaining) = self
                .state
                .idle
                .remaining(now, payload.settings.auto_lock_minutes)
        {
            let wakeup = remaining
                .min(Duration::from_secs(15))
                .max(Duration::from_secs(1));
            ctx.request_repaint_after(wakeup);
        }
    }

    fn track_presence_poll(&mut self, ctx: &Context, now: Instant) {
        let (poll_seconds, user_ids) = match (&self.state.stage, &self.state.payload) {
            (VaultStage::Unlocked { .. }, Some(payload)) => (
                payload.settings.presence_poll_seconds,
                payload
                    .accounts
                    .iter()
                    .map(|a| a.user_id)
                    .collect::<Vec<_>>(),
            ),
            _ => return,
        };

        if self.state.presence.is_rate_limited(now) {
            let rem = self.state.presence.remaining_rate_limit_secs(now);
            ctx.request_repaint_after(Duration::from_secs(rem.clamp(1, 5)));
            return;
        }

        if user_ids.is_empty() || poll_seconds == 0 {
            return;
        }

        if self.state.presence.is_auto_poll_due(now, poll_seconds) {
            self.state.presence.refreshing = true;
            self.state.presence.schedule_next_poll(now, poll_seconds);
            self.worker.send(WorkerCommand::RefreshPresence {
                user_ids,
                include_headshots: true,
            });
            return;
        }

        if let Some(due) = self.state.presence.next_auto_poll_at {
            let wait = due
                .saturating_duration_since(now)
                .min(Duration::from_secs(30))
                .max(Duration::from_secs(1));
            ctx.request_repaint_after(wait);
        }
    }

    fn show_sidebar(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) -> bool {
        let mut lock_clicked = false;
        let sidebar_frame = Frame::new()
            .fill(palette.bg_surface)
            .inner_margin(Margin::symmetric(8, 12))
            .stroke(Stroke::new(1.0, palette.border_subtle));

        Panel::left("ram_sidebar")
            .exact_size(170.0)
            .resizable(false)
            .frame(sidebar_frame)
            .show(ui, |ui| {
                let nav_items = [
                    (NavTab::Accounts, crate::icons::Icon::User, "Accounts"),
                    (
                        NavTab::MultiRoblox,
                        crate::icons::Icon::MultiWindow,
                        "Multi Roblox",
                    ),
                    (NavTab::Tiling, crate::icons::Icon::Grid, "Window Tiling"),
                    (NavTab::Settings, crate::icons::Icon::Sliders, "Settings"),
                    (NavTab::Console, crate::icons::Icon::Console, "Console"),
                ];

                for (tab, icon, label) in nav_items {
                    let active = self.state.active_tab == tab;
                    let fill = if active {
                        palette.bg_raised
                    } else {
                        Color32::TRANSPARENT
                    };
                    let hover_fill = if active {
                        palette.bg_raised
                    } else {
                        palette.bg_elevated
                    };
                    let border = if active {
                        palette.border_strong
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text_color = if active {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    };
                    let icon_color = if active {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    };

                    let resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(ui.available_width(), 32.0),
                        fill,
                        hover_fill,
                        border,
                        palette.border_strong,
                        Some(icon),
                        icon_color,
                        label,
                        text_color,
                        12.5,
                        true,
                        true,
                        ROUNDING_CONTROL,
                    );
                    if resp.clicked() {
                        self.state.active_tab = tab;
                        if tab == NavTab::Tiling {
                            self.worker.send(WorkerCommand::RefreshRobloxWindows);
                        }
                    }
                    ui.add_space(3.0);
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.label(
                        RichText::new(format!("Version : {}", env!("CARGO_PKG_VERSION")))
                            .color(palette.text_muted)
                            .small(),
                    );
                    ui.add_space(6.0);
                    let lock_resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(ui.available_width(), 32.0),
                        palette.bg_elevated,
                        palette.bg_raised,
                        palette.border_subtle,
                        palette.border_strong,
                        Some(crate::icons::Icon::Lock),
                        palette.text_secondary,
                        "Lock Vault",
                        palette.text_primary,
                        12.0,
                        false,
                        true,
                        ROUNDING_CONTROL,
                    );
                    if lock_resp.clicked() {
                        lock_clicked = true;
                    }
                });
            });

        lock_clicked
    }

    fn show_actions_panel(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) {
        let panel_frame = Frame::new()
            .fill(palette.bg_surface)
            .inner_margin(Margin::symmetric(12, 12))
            .stroke(Stroke::new(1.0, palette.border_subtle));

        let mut save_requested = false;
        let mut launch_cmds: Vec<WorkerCommand> = Vec::new();
        let mut refresh_clicked = false;
        let mut edit_note_clicked = false;
        let mut open_home_clicked = false;
        let mut open_advanced_launch = false;
        let mut open_discover_clicked = false;

        Panel::right("ram_actions_panel")
            .exact_size(252.0)
            .resizable(false)
            .frame(panel_frame)
            .show(ui, |ui| {
                ui.heading(
                    RichText::new("Actions")
                        .strong()
                        .size(16.0)
                        .color(palette.text_primary),
                );
                ui.add_space(4.0);

                let selected_count = self.state.selected.len();
                let current_text = if selected_count == 0 {
                    "Current: None selected".to_owned()
                } else if selected_count == 1 {
                    let name = self
                        .state
                        .primary_selected_account()
                        .map_or("—", |a| a.username.as_str());
                    format!("Current: {name}")
                } else {
                    format!("Current: {selected_count} accounts selected")
                };
                ui.label(
                    RichText::new(current_text)
                        .color(palette.text_secondary)
                        .small(),
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Place ID")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let search_resp = crate::icons::matte_button(
                            ui,
                            egui::vec2(22.0, 20.0),
                            Color32::TRANSPARENT,
                            palette.bg_raised,
                            Color32::TRANSPARENT,
                            palette.border_strong,
                            Some(crate::icons::Icon::Search),
                            palette.text_secondary,
                            "",
                            palette.text_secondary,
                            11.0,
                            false,
                            true,
                            ROUNDING_CONTROL,
                        );
                        if search_resp
                            .on_hover_text("Browse games on roblox.com/discover")
                            .clicked()
                        {
                            open_discover_clicked = true;
                        }
                    });
                });
                ui.add_sized(
                    [ui.available_width(), 30.0],
                    TextEdit::singleline(&mut self.state.quick_join.place_id_input)
                        .margin(Margin::symmetric(8, 6))
                        .hint_text("e.g. 2753915549"),
                );

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Private Server Link (Optional)")
                        .color(palette.text_secondary)
                        .small(),
                );
                ui.add_sized(
                    [ui.available_width(), 30.0],
                    TextEdit::singleline(&mut self.state.quick_join.private_link_input)
                        .password(true)
                        .margin(Margin::symmetric(8, 6))
                        .hint_text("VIP Link or Link Code"),
                );

                if let Some(err) = &self.state.quick_join.error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).color(palette.status_error).small());
                }

                ui.add_space(10.0);

                // Matte "→ Join Place ID" button + dropdown "v"
                let row_w = ui.available_width();
                let drop_w = 28.0;
                let gap = 4.0;
                let join_w = (row_w - drop_w - gap).max(120.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let join_resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(join_w, 34.0),
                        palette.bg_raised,
                        palette.accent,
                        palette.border_strong,
                        palette.accent,
                        Some(crate::icons::Icon::ArrowRight),
                        palette.text_primary,
                        "Join Place ID",
                        palette.text_primary,
                        12.0,
                        false,
                        !self.state.quick_join.submitting,
                        ROUNDING_CONTROL,
                    );
                    if join_resp.clicked() {
                        let targets = self.state.selected_launch_refs();
                        if targets.is_empty() {
                            self.state.quick_join.error =
                                Some("Select an account in the list first.".to_owned());
                        } else {
                            match self.state.quick_join.build_target() {
                                Ok((target, maybe_place_id)) => {
                                    self.state.quick_join.clear_sensitive();
                                    self.state.quick_join.error = None;
                                    self.state.quick_join.submitting = true;
                                    if let Some(pid) = maybe_place_id {
                                        self.state.record_recent_place(pid, None);
                                        save_requested = true;
                                    }
                                    launch_cmds.push(WorkerCommand::LaunchAccounts {
                                        accounts: targets,
                                        target,
                                    });
                                }
                                Err(msg) => {
                                    self.state.quick_join.error = Some(msg);
                                }
                            }
                        }
                    }

                    let drop_resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(drop_w, 34.0),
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
                    egui::Popup::menu(&drop_resp).show(|ui| {
                        ui.set_min_width(150.0);
                        if ui.button("Join User").clicked() {
                            self.state.active_modal = ActiveModal::JoinUser {
                                user_id_input: String::new(),
                                error: None,
                            };
                            ui.close();
                        }
                        if ui.button("Job ID").clicked() {
                            open_advanced_launch = true;
                            ui.close();
                        }
                        if ui.button("Small Server").clicked() {
                            let targets = self.state.selected_launch_refs();
                            if targets.is_empty() {
                                self.state.quick_join.error =
                                    Some("Select an account in the list first.".to_owned());
                            } else {
                                match self.state.quick_join.place_id_input.trim().parse::<u64>() {
                                    Ok(place_id) if place_id > 0 => {
                                        self.state.quick_join.error = None;
                                        self.state.quick_join.submitting = true;
                                        self.state.record_recent_place(place_id, None);
                                        save_requested = true;
                                        launch_cmds.push(WorkerCommand::LaunchSmallServer {
                                            accounts: targets,
                                            place_id,
                                        });
                                    }
                                    _ => {
                                        self.state.quick_join.error = Some(
                                            "Enter a valid numeric Place ID first.".to_owned(),
                                        );
                                    }
                                }
                            }
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Save Current Game").clicked() {
                            match self.state.quick_join.place_id_input.trim().parse::<u64>() {
                                Ok(place_id) if place_id > 0 => {
                                    self.state.quick_join.error = None;
                                    self.state.record_recent_place(place_id, None);
                                    save_requested = true;
                                    let msg = format!("Saved Place {place_id} to Recent games.");
                                    self.state.notice = Some(StatusNotice::success(msg.clone()));
                                    self.state.log_activity(
                                        NoticeKind::Success,
                                        msg,
                                        now_unix_secs(),
                                    );
                                }
                                _ => {
                                    self.state.quick_join.error =
                                        Some("Enter a valid numeric Place ID to save.".to_owned());
                                }
                            }
                            ui.close();
                        }
                    });
                });

                ui.add_space(12.0);
                ui.label(
                    RichText::new("Recent games")
                        .color(palette.text_secondary)
                        .small(),
                );
                ui.add_space(4.0);

                let recent_places = self
                    .state
                    .payload
                    .as_ref()
                    .map(|p| p.settings.recent_places.clone())
                    .unwrap_or_default();

                let recent_frame = Frame::new()
                    .fill(palette.bg_elevated)
                    .stroke(Stroke::new(1.0, palette.border_subtle))
                    .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
                    .inner_margin(Margin::same(6));
                let recent_h = (ui.available_height() - 122.0).clamp(80.0, 220.0);

                recent_frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(recent_h);
                    ui.set_max_height(recent_h);

                    if recent_places.is_empty() {
                        ui.label(
                            RichText::new("Launched games will appear here.")
                                .color(palette.text_muted)
                                .small(),
                        );
                    } else {
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for place in &recent_places {
                                    let text = match &place.label {
                                        Some(label) if !label.trim().is_empty() => {
                                            format!("{label} ({})", place.place_id)
                                        }
                                        _ => format!("Place {}", place.place_id),
                                    };
                                    if ui
                                        .selectable_label(false, RichText::new(text).small())
                                        .clicked()
                                    {
                                        self.state.quick_join.place_id_input =
                                            place.place_id.to_string();
                                        self.state.quick_join.error = None;
                                    }
                                }
                            });
                    }
                });

                // Bottom stacked matte action buttons with vector icons
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let home_resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(ui.available_width(), 32.0),
                        palette.bg_elevated,
                        palette.bg_raised,
                        palette.border_subtle,
                        palette.border_strong,
                        Some(crate::icons::Icon::Home),
                        palette.text_secondary,
                        "Launch Roblox Home",
                        palette.text_primary,
                        12.0,
                        false,
                        true,
                        ROUNDING_CONTROL,
                    );
                    if home_resp.clicked() {
                        open_home_clicked = true;
                    }

                    ui.add_space(6.0);

                    let total_accounts =
                        self.state.payload.as_ref().map_or(0, |p| p.accounts.len());
                    let refresh_label = if self.state.presence.refreshing {
                        "Refreshing..."
                    } else {
                        "Refresh List"
                    };
                    let can_refresh = !self.state.presence.refreshing && total_accounts > 0;
                    let refresh_fg = if can_refresh {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    };
                    let refresh_resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(ui.available_width(), 32.0),
                        palette.bg_elevated,
                        palette.bg_raised,
                        palette.border_subtle,
                        palette.border_strong,
                        Some(crate::icons::Icon::Refresh),
                        refresh_fg,
                        refresh_label,
                        refresh_fg,
                        12.0,
                        false,
                        can_refresh,
                        ROUNDING_CONTROL,
                    );
                    if refresh_resp.clicked() {
                        refresh_clicked = true;
                    }

                    ui.add_space(6.0);

                    let has_single = selected_count == 1;
                    let edit_fg = if has_single {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    };
                    let edit_resp = crate::icons::matte_button(
                        ui,
                        egui::vec2(ui.available_width(), 32.0),
                        palette.bg_elevated,
                        palette.bg_raised,
                        palette.border_subtle,
                        palette.border_strong,
                        Some(crate::icons::Icon::Pencil),
                        edit_fg,
                        "Edit Note",
                        edit_fg,
                        12.0,
                        false,
                        has_single,
                        ROUNDING_CONTROL,
                    );
                    if edit_resp.clicked() {
                        edit_note_clicked = true;
                    }
                });
            });

        if save_requested {
            self.request_save();
        }
        for cmd in launch_cmds {
            self.worker.send(cmd);
        }
        if refresh_clicked {
            let user_ids = self.state.all_user_ids();
            self.state.presence.refreshing = true;
            self.worker.send(WorkerCommand::RefreshPresence {
                user_ids,
                include_headshots: true,
            });
        }
        if edit_note_clicked && let Some(acc) = self.state.primary_selected_account() {
            self.state.active_modal = ActiveModal::EditAccount(EditAccountForm::from_account(acc));
        }
        if open_discover_clicked {
            match crate::platform::open_roblox_discover() {
                Ok(()) => {
                    let msg = "Opened https://www.roblox.com/discover in your default browser.";
                    self.state.notice = Some(StatusNotice::info(msg));
                    self.state
                        .log_activity(NoticeKind::Info, msg, now_unix_secs());
                }
                Err(err) => {
                    self.state.notice = Some(StatusNotice::warning(err));
                }
            }
        }
        if open_home_clicked {
            match launch_roblox_home() {
                Ok(()) => {
                    let msg = "Opened Roblox Home (roblox://).";
                    self.state.notice = Some(StatusNotice::info(msg));
                    self.state
                        .log_activity(NoticeKind::Info, msg, now_unix_secs());
                }
                Err(err) => {
                    self.state.notice = Some(StatusNotice::warning(err.clone()));
                    self.state
                        .log_activity(NoticeKind::Warning, err, now_unix_secs());
                }
            }
        }
        if open_advanced_launch {
            let refs = self.state.selected_launch_refs();
            self.state.launch_form.open_for(refs);
            self.state.launch_form.place_id_input = self.state.quick_join.place_id_input.clone();
            self.state.active_modal = ActiveModal::Launch;
        }
    }
}

impl eframe::App for RamApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        self.drain_worker_events(now);
        self.track_idle(ctx, now);
        self.track_presence_poll(ctx, now);
        self.sync_theme(ctx);

        // Ctrl+F focuses the account search box
        if matches!(self.state.stage, VaultStage::Unlocked { .. })
            && ctx.input(|i| i.modifiers.command && i.key_pressed(Key::F))
        {
            self.state.active_tab = NavTab::Accounts;
            self.state.focus_search_requested = true;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let palette = ThemePalette::for_theme(self.state.current_theme());

        if matches!(self.state.stage, VaultStage::Unlocked { .. }) {
            let lock_clicked = self.show_sidebar(ui, &palette);

            if self.state.active_tab == NavTab::Accounts {
                self.show_actions_panel(ui, &palette);
            }

            let mut dismiss_notice = false;
            if let Some(notice) = self.state.notice.clone() {
                let notice_frame = Frame::new()
                    .fill(palette.bg_elevated)
                    .inner_margin(Margin::symmetric(WINDOW_MARGIN, 4))
                    .stroke(Stroke::new(1.0, palette.border_subtle));
                Panel::bottom("ram_status_bar")
                    .frame(notice_frame)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&notice.message)
                                    .color(palette.notice_color(notice.kind))
                                    .small(),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    dismiss_notice = true;
                                }
                            });
                        });
                    });
            }

            let central_frame = Frame::new()
                .fill(palette.bg_canvas)
                .inner_margin(Margin::same(WINDOW_MARGIN));
            CentralPanel::default().frame(central_frame).show(ui, |ui| {
                match self.state.active_tab {
                    NavTab::Accounts => {
                        let acct_actions = views::accounts::show(ui, &mut self.state, &palette);
                        if let Some(text) = acct_actions.copy_text {
                            ui.ctx().copy_text(text);
                            self.state.notice =
                                Some(StatusNotice::info("Copied User ID to clipboard."));
                        }
                        for cmd in acct_actions.commands {
                            self.worker.send(cmd);
                        }
                        if acct_actions.save_requested {
                            self.request_save();
                        }
                    }
                    NavTab::MultiRoblox => {
                        let actions =
                            views::accounts::show_multi_roblox_tab(ui, &mut self.state, &palette);
                        for cmd in actions.commands {
                            self.worker.send(cmd);
                        }
                        if actions.save_requested {
                            self.request_save();
                        }
                    }
                    NavTab::Tiling => {
                        let actions =
                            views::accounts::show_tiling_tab(ui, &mut self.state, &palette);
                        for cmd in actions.commands {
                            self.worker.send(cmd);
                        }
                        if actions.save_requested {
                            self.request_save();
                        }
                    }
                    NavTab::Settings => {
                        let actions = views::settings::show(ui, &mut self.state, &palette);
                        if let Some(text) = actions.copy_text {
                            ui.ctx().copy_text(text);
                        }
                        for cmd in actions.commands {
                            self.worker.send(cmd);
                        }
                        if actions.save_requested {
                            self.request_save();
                        }
                    }
                    NavTab::Console => {
                        views::accounts::show_console_tab(ui, &mut self.state, &palette);
                    }
                }

                // Shared modals
                let import_cmds = views::import::show(ui, &mut self.state, &palette);
                for cmd in import_cmds {
                    self.worker.send(cmd);
                }
                let launch_cmds = views::launch::show(ui, &mut self.state, &palette);
                for cmd in launch_cmds {
                    self.worker.send(cmd);
                }
                if let Some(cmd) = show_join_user_modal(ui, &mut self.state, &palette) {
                    self.worker.send(cmd);
                }
            });

            if dismiss_notice {
                self.state.notice = None;
            }
            if lock_clicked {
                self.lock_now();
            }
        } else {
            let central_frame = Frame::new()
                .fill(palette.bg_canvas)
                .inner_margin(Margin::same(WINDOW_MARGIN));
            CentralPanel::default().frame(central_frame).show(ui, |ui| {
                let cmds = views::unlock::show(ui, &mut self.state, &palette);
                for cmd in cmds {
                    self.worker.send(cmd);
                }
            });
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.lock_now();
        self.state.multi_instance_status = MultiInstanceStatus::Disabled;
        self.worker.send(WorkerCommand::Shutdown);
    }
}

fn show_join_user_modal(
    ui: &mut egui::Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> Option<WorkerCommand> {
    if !matches!(state.active_modal, ActiveModal::JoinUser { .. }) {
        return None;
    }

    let targets = state.selected_launch_refs();
    let mut open = true;
    let mut close_now = false;
    let mut submitted_user_id: Option<u64> = None;

    egui::Window::new("Join User")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            let ActiveModal::JoinUser {
                user_id_input,
                error,
            } = &mut state.active_modal
            else {
                return;
            };
            ui.set_width(340.0);
            ui.label(
                RichText::new("Enter the Roblox User ID to join their current server:")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_space(4.0);
            ui.add_sized(
                [ui.available_width(), 26.0],
                TextEdit::singleline(user_id_input).hint_text("e.g. 123456789"),
            );
            if let Some(err) = error {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(err.as_str())
                        .color(palette.status_error)
                        .small(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let join_btn = Button::new(RichText::new("Join").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui.add(join_btn).clicked() {
                    if targets.is_empty() {
                        *error = Some("Select an account in the list first.".to_owned());
                    } else {
                        match user_id_input.trim().parse::<u64>() {
                            Ok(uid) if uid > 0 => {
                                submitted_user_id = Some(uid);
                            }
                            _ => {
                                *error = Some("Enter a valid numeric Roblox User ID.".to_owned());
                            }
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    close_now = true;
                }
            });
        });

    if let Some(target_user_id) = submitted_user_id {
        state.quick_join.submitting = true;
        state.quick_join.error = None;
        state.active_modal = ActiveModal::None;
        return Some(WorkerCommand::LaunchJoinUser {
            accounts: targets,
            target_user_id,
        });
    }
    if !open || close_now {
        state.active_modal = ActiveModal::None;
    }
    None
}
