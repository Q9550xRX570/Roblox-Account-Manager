//! `eframe::App` shell coordinating theme application, idle auto-lock, background worker events,
//! and view routing.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align, Button, CentralPanel, Context, Frame, Layout, Margin, Panel, RichText};
use ram_core::{KeyProtector, ThemeId};
use ram_roblox::RobloxClient;

use crate::platform::{default_backup_dir, default_backup_filename, now_unix_secs};
use crate::state::{
    ActiveModal, AppState, MultiInstanceStatus, StatusNotice, VaultStage, protector_mode_label,
};
use crate::theme::{ThemePalette, WINDOW_MARGIN, apply_theme};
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
                    self.state.notice = Some(StatusNotice::success(format!(
                        "Vault unlocked ({}).",
                        protector_mode_label(mode)
                    )));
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
                        self.state.notice =
                            Some(StatusNotice::error(format!("Save failed: {err}")));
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
                        now_unix_secs(),
                    );
                    let ok_count = outcomes.iter().filter(|o| o.result.is_ok()).count();
                    let err_count = outcomes.len().saturating_sub(ok_count);
                    if ok_count > 0 {
                        self.request_save();
                        self.state.notice = Some(StatusNotice::success(format!(
                            "Imported {ok_count} account(s) ({err_count} rejected)."
                        )));
                    } else {
                        self.state.notice = Some(StatusNotice::warning(format!(
                            "No accounts imported ({err_count} rejected)."
                        )));
                    }
                }
                WorkerEvent::LaunchFinished { outcomes } => {
                    let (ok_count, err_count) =
                        self.state.apply_launch_results(outcomes, now_unix_secs());
                    if ok_count > 0 {
                        self.request_save();
                    }
                    if ok_count > 0 && err_count == 0 {
                        self.state.notice = Some(StatusNotice::success(format!(
                            "Launched {ok_count} account(s)."
                        )));
                    } else if ok_count > 0 {
                        self.state.notice = Some(StatusNotice::warning(format!(
                            "Launched {ok_count} account(s), {err_count} failed."
                        )));
                    } else if err_count > 0 {
                        self.state.notice = Some(StatusNotice::error(format!(
                            "Launch failed for {err_count} account(s)."
                        )));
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
                        self.state.notice = Some(StatusNotice::warning(format!(
                            "Roblox presence rate-limited (HTTP 429). Retrying in ~{secs}s."
                        )));
                    } else if let Some(err) = err_copy {
                        self.state.notice =
                            Some(StatusNotice::warning(format!("Presence refresh: {err}")));
                    }
                }
                WorkerEvent::MultiInstanceStatusChanged { status } => {
                    match &status {
                        MultiInstanceStatus::AlreadyRunning => {
                            self.state.notice = Some(StatusNotice::warning(
                                "Multi-Instance unavailable: Roblox appears to already be running.",
                            ));
                        }
                        MultiInstanceStatus::Unavailable(err) => {
                            self.state.notice = Some(StatusNotice::warning(format!(
                                "Multi-Instance unavailable: {err}"
                            )));
                        }
                        MultiInstanceStatus::Active
                        | MultiInstanceStatus::Disabled
                        | MultiInstanceStatus::Acquiring => {}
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
                        self.state.notice = Some(StatusNotice::error(msg));
                    } else {
                        self.state.tiling.window_count = Some(tiled_count);
                        self.state.tiling.window_error = None;
                        let msg = format!(
                            "Tiled {tiled_count} window(s) ({}).",
                            crate::state::tile_layout_label(layout)
                        );
                        self.state.tiling.last_status = Some(StatusNotice::success(msg.clone()));
                        self.state.notice = Some(StatusNotice::success(msg));
                    }
                }
                WorkerEvent::ModeMigrated { new_mode } => {
                    self.state.stage = VaultStage::Unlocked { mode: new_mode };
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    self.state.settings_form.feedback = Some(StatusNotice::success(format!(
                        "Vault protection updated to {}.",
                        protector_mode_label(new_mode)
                    )));
                }
                WorkerEvent::ModeMigrationFailed { error } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    self.state.settings_form.feedback = Some(StatusNotice::error(error));
                }
                WorkerEvent::BackupExported { path } => {
                    self.state.settings_form.busy = false;
                    self.state.settings_form.clear_secrets();
                    self.state.settings_form.feedback = Some(StatusNotice::success(format!(
                        "Backup exported to {}.",
                        path.display()
                    )));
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
                            "Replaced vault with backup ({count} accounts)."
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
            // Schedule a gentle wakeup so idle auto-lock triggers even without pointer input.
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
}

impl eframe::App for RamApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        self.drain_worker_events(now);
        self.track_idle(ctx, now);
        self.track_presence_poll(ctx, now);
        self.sync_theme(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let palette = ThemePalette::for_theme(self.state.current_theme());

        if matches!(self.state.stage, VaultStage::Unlocked { .. }) {
            let mut lock_clicked = false;
            let mut import_clicked = false;
            let mut settings_clicked = false;
            let mut dismiss_notice = false;

            let top_frame = Frame::new()
                .fill(palette.bg_surface)
                .inner_margin(Margin::symmetric(WINDOW_MARGIN, 8))
                .stroke(egui::Stroke::new(1.0, palette.border_subtle));
            Panel::top("ram_top_bar").frame(top_frame).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Roblox Account Manager")
                            .strong()
                            .color(palette.text_primary),
                    );
                    if let VaultStage::Unlocked { mode } = self.state.stage {
                        palette.pill_frame(palette.text_secondary).show(ui, |ui| {
                            ui.label(
                                RichText::new(protector_mode_label(mode))
                                    .color(palette.text_secondary)
                                    .small(),
                            );
                        });
                    }
                    let multi_color = match self.state.multi_instance_status {
                        MultiInstanceStatus::Active => palette.status_online,
                        MultiInstanceStatus::AlreadyRunning => palette.status_warning,
                        MultiInstanceStatus::Unavailable(_) => palette.status_error,
                        MultiInstanceStatus::Acquiring => palette.accent,
                        MultiInstanceStatus::Disabled => palette.text_muted,
                    };
                    palette.pill_frame(multi_color).show(ui, |ui| {
                        ui.label(
                            RichText::new(self.state.multi_instance_status.label())
                                .color(multi_color)
                                .small(),
                        );
                    });
                    if self.state.saving {
                        ui.label(RichText::new("Saving...").color(palette.text_muted).small());
                    } else if self.state.dirty {
                        ui.label(
                            RichText::new("Unsaved changes")
                                .color(palette.status_warning)
                                .small(),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Lock").clicked() {
                            lock_clicked = true;
                        }
                        if ui.button("Settings").clicked() {
                            settings_clicked = true;
                        }
                        let import_btn =
                            Button::new(RichText::new("+ Import").color(palette.on_accent()))
                                .fill(palette.accent);
                        if ui.add(import_btn).clicked() {
                            import_clicked = true;
                        }
                    });
                });
            });

            if let Some(notice) = self.state.notice.clone() {
                let notice_frame = Frame::new()
                    .fill(palette.bg_elevated)
                    .inner_margin(Margin::symmetric(WINDOW_MARGIN, 4))
                    .stroke(egui::Stroke::new(1.0, palette.border_subtle));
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
                let acct_actions = views::accounts::show(ui, &mut self.state, &palette);
                if let Some(text) = acct_actions.copy_text {
                    ui.ctx().copy_text(text);
                    self.state.notice = Some(StatusNotice::info("Copied User ID to clipboard."));
                }
                for cmd in acct_actions.commands {
                    self.worker.send(cmd);
                }
                if acct_actions.save_requested {
                    self.request_save();
                }

                let import_cmds = views::import::show(ui, &mut self.state, &palette);
                for cmd in import_cmds {
                    self.worker.send(cmd);
                }

                let launch_cmds = views::launch::show(ui, &mut self.state, &palette);
                for cmd in launch_cmds {
                    self.worker.send(cmd);
                }

                let settings_actions = views::settings::show(ui, &mut self.state, &palette);
                if let Some(text) = settings_actions.copy_text {
                    ui.ctx().copy_text(text);
                }
                for cmd in settings_actions.commands {
                    self.worker.send(cmd);
                }
                if settings_actions.save_requested {
                    self.request_save();
                }
            });

            if dismiss_notice {
                self.state.notice = None;
            }
            if import_clicked {
                self.state.import_form.outcomes.clear();
                self.state.active_modal = ActiveModal::Import;
            }
            if settings_clicked {
                self.state.settings_form.feedback = None;
                self.state.active_modal = ActiveModal::Settings;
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
