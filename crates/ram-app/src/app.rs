//! `eframe::App` shell implementing the frameless matte desktop layout matching Evanovar's
//! Roblox Account Manager:
//! - Custom `32px` title bar (emblem + title + drag + minimize/close) & `20x20` resize grip
//! - Optional `380x190` startup splash screen with `220ms OutCubic` cross-fade
//! - Reorderable / hideable left navigation sidebar with right-click menu & `Lock Vault` footer
//! - Right `252px` Actions panel with split `Join Place ID` button
//! - `150ms OutCubic` page fade transitions & live 19-token theme syncing

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Button, CentralPanel, Color32, Context, CornerRadius, CursorIcon, Frame, Id,
    Key, Layout, Margin, Order, Panel, Pos2, Rect, ResizeDirection, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, Vec2, ViewportCommand, WindowLevel,
};
use ram_core::KeyProtector;
use ram_roblox::RobloxClient;

use crate::icons::{self, Icon};
use crate::platform::{
    default_backup_dir, default_backup_filename, launch_roblox_home, now_unix_secs,
};
use crate::state::{
    ActiveModal, AppState, EditAccountForm, MultiInstanceStatus, NavTab, NoticeKind, StatusNotice,
    VaultStage, protector_mode_label,
};
use crate::theme::{
    FONT_BODY, FONT_MICRO, FONT_MODAL_TITLE, FONT_SECTION_HEADER, FONT_SUB, FONT_TITLE_BAR,
    RIGHT_PANEL_WIDTH, ROUNDING_CONTROL, ROUNDING_DRAG_PILL, TITLE_BAR_HEIGHT, ThemePalette,
    WINDOW_MARGIN, apply_palette, ease_out_cubic,
};
use crate::ui_prefs::{NavTabId, move_item_to_slot};
use crate::views;
use crate::worker::{WorkerCommand, WorkerEvent, WorkerHandle};

/// Transient hold-and-drag state for reordering sidebar navigation tabs.
#[derive(Debug, Clone, Default)]
struct NavDragState {
    source_tab: Option<NavTabId>,
    press_pos: Option<Pos2>,
    press_time: Option<Instant>,
    active: bool,
}

/// Main desktop application state implementing [`eframe::App`].
pub struct RamApp {
    state: AppState,
    worker: WorkerHandle,
    applied_palette: Option<ThemePalette>,
    applied_always_on_top: Option<bool>,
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

        let initial_palette = state.active_palette();
        apply_palette(&cc.egui_ctx, &initial_palette);

        let aot = state.ui_prefs.always_on_top;
        if aot {
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
        }

        Self {
            state,
            worker,
            applied_palette: Some(initial_palette),
            applied_always_on_top: Some(aot),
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
                    if self.state.splash_fade_started_at.is_none() {
                        self.state.splash_fade_started_at = Some(now);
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

    fn save_ui_prefs(&mut self) {
        if let Err(err) = self.state.persist_ui_prefs() {
            self.state.notice = Some(StatusNotice::warning(err));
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
        let desired = self.state.active_palette();
        if self.applied_palette.as_ref() != Some(&desired) {
            apply_palette(ctx, &desired);
            self.applied_palette = Some(desired);
        }
        let aot = self.state.ui_prefs.always_on_top;
        if self.applied_always_on_top != Some(aot) {
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if aot {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }));
            self.applied_always_on_top = Some(aot);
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

    /// Custom `32px` frameless title bar (`PANEL` bg, `1px solid LINE` bottom border).
    fn show_title_bar(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) {
        let frame = Frame::new().fill(palette.panel).inner_margin(Margin::ZERO);

        Panel::top("ram_custom_title_bar")
            .exact_size(TITLE_BAR_HEIGHT)
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                let full_rect = ui.max_rect();
                ui.painter().line_segment(
                    [full_rect.left_bottom(), full_rect.right_bottom()],
                    Stroke::new(1.0, palette.line),
                );

                ui.horizontal(|ui| {
                    ui.set_height(TITLE_BAR_HEIGHT);
                    ui.spacing_mut().item_spacing.x = 0.0;

                    let controls_w = 60.0;
                    let drag_w = (full_rect.width() - controls_w).max(120.0);
                    let (drag_rect, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, TITLE_BAR_HEIGHT), Sense::drag());
                    if drag_resp.drag_started() {
                        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                    }

                    // 16x16 app emblem at left padding 10px + 8px gap + bold 12px title
                    let icon_rect = Rect::from_center_size(
                        Pos2::new(drag_rect.left() + 18.0, drag_rect.center().y),
                        Vec2::splat(16.0),
                    );
                    icons::paint_app_icon(ui.painter(), icon_rect, palette.accent, palette.panel);

                    let title_text = "Roblox Account Manager";
                    let title_pos = Pos2::new(drag_rect.left() + 34.0, drag_rect.center().y);
                    ui.painter().text(
                        title_pos,
                        Align2::LEFT_CENTER,
                        title_text,
                        egui::FontId::proportional(FONT_TITLE_BAR),
                        palette.text,
                    );
                    ui.painter().text(
                        Pos2::new(title_pos.x + 0.45, title_pos.y),
                        Align2::LEFT_CENTER,
                        title_text,
                        egui::FontId::proportional(FONT_TITLE_BAR),
                        palette.text,
                    );

                    // Window controls on the right: Minimize (-) & Close (x)
                    let (min_rect, min_resp) =
                        ui.allocate_exact_size(Vec2::new(30.0, TITLE_BAR_HEIGHT), Sense::click());
                    if min_resp.hovered() {
                        ui.painter().rect_filled(min_rect, 0, palette.select);
                    }
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(min_rect.center(), Vec2::splat(12.0)),
                        Icon::Minus,
                        if min_resp.hovered() {
                            palette.text
                        } else {
                            palette.muted
                        },
                    );
                    if min_resp.clicked() {
                        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
                    }

                    let (close_rect, close_resp) =
                        ui.allocate_exact_size(Vec2::new(30.0, TITLE_BAR_HEIGHT), Sense::click());
                    if close_resp.hovered() {
                        ui.painter()
                            .rect_filled(close_rect, 0, palette.danger_surface);
                    }
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(close_rect.center(), Vec2::splat(12.0)),
                        Icon::Close,
                        if close_resp.hovered() {
                            palette.on_danger
                        } else {
                            palette.muted
                        },
                    );
                    if close_resp.clicked() {
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            });
    }

    fn tab_icon(tab: NavTabId) -> Icon {
        match tab {
            NavTabId::Accounts => Icon::Accounts,
            NavTabId::MultiRoblox => Icon::Windows,
            NavTabId::Tiling => Icon::Grid,
            NavTabId::Settings => Icon::Sliders,
            NavTabId::Console => Icon::Terminal,
        }
    }

    fn show_sidebar(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) -> bool {
        let mut lock_clicked = false;
        let mut prefs_dirty = false;
        let is_setup = !matches!(self.state.stage, VaultStage::Unlocked { .. });

        // Fixed width = max(122px, widest_label + 64px)
        let widest_label = NavTabId::DEFAULT_ORDER
            .iter()
            .map(|t| {
                ui.painter()
                    .layout_no_wrap(
                        t.label().to_owned(),
                        egui::FontId::proportional(FONT_TITLE_BAR),
                        palette.text,
                    )
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max);
        let sidebar_w = (widest_label + 64.0).max(122.0);

        let sidebar_frame = Frame::new()
            .fill(palette.panel)
            .inner_margin(Margin::symmetric(8, 10));

        Panel::left("ram_sidebar")
            .exact_size(sidebar_w)
            .resizable(false)
            .frame(sidebar_frame)
            .show(ui, |ui| {
                // Crisp 1px right divider
                let full_r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(full_r.right() + 8.0, full_r.top() - 10.0),
                        Pos2::new(full_r.right() + 8.0, full_r.bottom() + 10.0),
                    ],
                    Stroke::new(1.0, palette.line),
                );

                if is_setup {
                    let _ = icons::nav_tab_button(
                        ui,
                        ui.available_width(),
                        Icon::Shield,
                        "Setup",
                        true,
                        palette,
                        self.state.ui_prefs.smooth_animations,
                        Id::unique("nav_tab_setup"),
                    );
                } else {
                    let drag_id = Id::unique("ram_nav_drag_state");
                    let mut nav_drag: NavDragState = ui
                        .ctx()
                        .data_mut(|d| d.get_temp(drag_id))
                        .unwrap_or_default();

                    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
                    let pointer_down = ui.input(|i| i.pointer.primary_down());
                    let pointer_released = ui.input(|i| i.pointer.primary_released());
                    let now = Instant::now();

                    let order = self.state.ui_prefs.nav_order.clone();
                    let hidden_tabs = self.state.ui_prefs.hidden_tabs.clone();
                    let mut tab_rects: Vec<(usize, NavTabId, Rect)> = Vec::new();
                    let mut pending_hide: Option<NavTabId> = None;
                    let mut pending_show: Option<NavTabId> = None;
                    let mut pending_reset = false;

                    for (idx, tab_id) in order.iter().copied().enumerate() {
                        if self.state.ui_prefs.is_tab_hidden(tab_id) {
                            continue;
                        }
                        let tab = tab_id.to_tab();
                        let active = self.state.active_tab == tab;
                        let resp = icons::nav_tab_button(
                            ui,
                            ui.available_width(),
                            Self::tab_icon(tab_id),
                            tab_id.label(),
                            active,
                            palette,
                            self.state.ui_prefs.smooth_animations,
                            Id::unique(("nav_tab", tab_id.label())),
                        );
                        tab_rects.push((idx, tab_id, resp.rect));

                        if resp.is_pointer_button_down_on() && nav_drag.source_tab.is_none() {
                            nav_drag.source_tab = Some(tab_id);
                            nav_drag.press_pos = pointer_pos;
                            nav_drag.press_time = Some(now);
                        }

                        if resp.clicked() && !nav_drag.active && self.state.active_tab != tab {
                            self.state.active_tab = tab;
                            self.state.last_tab_switch_at = now;
                            if tab == NavTab::Tiling {
                                self.worker.send(WorkerCommand::RefreshRobloxWindows);
                            }
                        }

                        resp.context_menu(|ui| {
                            let can_hide =
                                tab_id != NavTabId::Accounts && tab_id != NavTabId::Settings;
                            if ui
                                .add_enabled(
                                    can_hide,
                                    Button::new(
                                        RichText::new(format!("Hide {}", tab_id.label()))
                                            .size(FONT_BODY),
                                    ),
                                )
                                .clicked()
                            {
                                pending_hide = Some(tab_id);
                                ui.close();
                            }
                            if !hidden_tabs.is_empty() {
                                ui.menu_button(
                                    RichText::new("Show Category").size(FONT_BODY),
                                    |ui| {
                                        for h in &hidden_tabs {
                                            if ui
                                                .button(RichText::new(h.label()).size(FONT_BODY))
                                                .clicked()
                                            {
                                                pending_show = Some(*h);
                                                ui.close();
                                            }
                                        }
                                    },
                                );
                            }
                            ui.separator();
                            if ui
                                .button(RichText::new("Set to Default").size(FONT_BODY))
                                .clicked()
                            {
                                pending_reset = true;
                                ui.close();
                            }
                        });

                        ui.add_space(6.0);
                    }

                    // Hold-and-drag (350ms or > 8px drag) reordering pill & 2px ACCENT line
                    if let Some(src) = nav_drag.source_tab
                        && pointer_down
                    {
                        let held = nav_drag.press_time.is_some_and(|t| {
                            now.saturating_duration_since(t) >= Duration::from_millis(350)
                        });
                        let moved = match (nav_drag.press_pos, pointer_pos) {
                            (Some(s), Some(c)) => s.distance(c) > 8.0,
                            _ => false,
                        };
                        if held || moved {
                            nav_drag.active = true;
                            ui.ctx().request_repaint();
                        }
                        if nav_drag.active
                            && let Some(cur) = pointer_pos
                        {
                            let mut line_y = tab_rects.last().map_or(0.0, |(_, _, r)| r.bottom());
                            for &(_, _, r) in &tab_rects {
                                if cur.y < r.center().y {
                                    line_y = r.top() - 3.0;
                                    break;
                                }
                            }
                            if let Some((_, _, first_r)) = tab_rects.first() {
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(first_r.left(), line_y),
                                        Pos2::new(first_r.right(), line_y),
                                    ],
                                    Stroke::new(2.0, palette.accent),
                                );
                            }
                            egui::Area::new(Id::unique("ram_nav_drag_pill"))
                                .order(Order::Tooltip)
                                .fixed_pos(cur + Vec2::new(10.0, 6.0))
                                .interactable(false)
                                .show(ui.ctx(), |ui| {
                                    Frame::new()
                                        .fill(palette.pressed)
                                        .stroke(Stroke::new(1.0, palette.hover))
                                        .corner_radius(CornerRadius::same(ROUNDING_DRAG_PILL))
                                        .inner_margin(Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let (ir, _) = ui.allocate_exact_size(
                                                    Vec2::splat(14.0),
                                                    Sense::hover(),
                                                );
                                                icons::paint(
                                                    ui.painter(),
                                                    ir,
                                                    Self::tab_icon(src),
                                                    palette.accent_text,
                                                );
                                                ui.label(
                                                    RichText::new(src.label())
                                                        .size(FONT_TITLE_BAR)
                                                        .color(palette.text),
                                                );
                                            });
                                        });
                                });
                        }
                    }

                    if pointer_released && nav_drag.source_tab.is_some() {
                        if nav_drag.active
                            && let (Some(src), Some(cur)) = (nav_drag.source_tab, pointer_pos)
                            && let Some(from_idx) =
                                self.state.ui_prefs.nav_order.iter().position(|t| *t == src)
                        {
                            let mut insert_at = tab_rects
                                .last()
                                .map_or(self.state.ui_prefs.nav_order.len(), |(idx, _, _)| idx + 1);
                            for &(idx, _, r) in &tab_rects {
                                if cur.y < r.center().y {
                                    insert_at = idx;
                                    break;
                                }
                            }
                            if move_item_to_slot(
                                &mut self.state.ui_prefs.nav_order,
                                from_idx,
                                insert_at,
                            ) {
                                prefs_dirty = true;
                            }
                        }
                        nav_drag = NavDragState::default();
                    }

                    ui.ctx().data_mut(|d| d.insert_temp(drag_id, nav_drag));

                    if let Some(h) = pending_hide {
                        self.state.ui_prefs.hide_tab(h);
                        if self.state.active_tab == h.to_tab() {
                            self.state.active_tab = NavTab::Accounts;
                        }
                        prefs_dirty = true;
                    }
                    if let Some(s) = pending_show {
                        self.state.ui_prefs.show_tab(s);
                        prefs_dirty = true;
                    }
                    if pending_reset {
                        self.state.ui_prefs.reset_nav();
                        prefs_dirty = true;
                    }
                }

                // Bottom footer: "Lock Vault" button + "Version : X.Y.Z" (9px MUTED)
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.label(
                        RichText::new(format!("Version : {}", env!("CARGO_PKG_VERSION")))
                            .color(palette.muted)
                            .size(FONT_MICRO),
                    );
                    ui.add_space(6.0);
                    if !is_setup {
                        let lock_resp = icons::matte_button(
                            ui,
                            Vec2::new(ui.available_width(), 28.0),
                            palette.input,
                            palette.select,
                            palette.line,
                            palette.hover,
                            Some(Icon::Lock),
                            palette.muted,
                            "Lock Vault",
                            palette.text,
                            FONT_BODY,
                            false,
                            true,
                            ROUNDING_CONTROL,
                        );
                        if lock_resp.clicked() {
                            lock_clicked = true;
                        }
                    }
                });
            });

        if prefs_dirty {
            self.save_ui_prefs();
        }
        lock_clicked
    }

    fn show_actions_panel(&mut self, ui: &mut egui::Ui, palette: &ThemePalette) {
        let panel_frame = Frame::new()
            .fill(palette.panel)
            .inner_margin(Margin::symmetric(10, 10));

        let mut save_requested = false;
        let mut launch_cmds: Vec<WorkerCommand> = Vec::new();
        let mut refresh_clicked = false;
        let mut edit_note_clicked = false;
        let mut open_home_clicked = false;
        let mut open_advanced_launch = false;
        let mut open_discover_clicked = false;
        let smooth = self.state.ui_prefs.smooth_animations;

        Panel::right("ram_actions_panel")
            .exact_size(RIGHT_PANEL_WIDTH)
            .resizable(false)
            .frame(panel_frame)
            .show(ui, |ui| {
                // Crisp 1px left divider
                let full_r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(full_r.left() - 10.0, full_r.top() - 10.0),
                        Pos2::new(full_r.left() - 10.0, full_r.bottom() + 10.0),
                    ],
                    Stroke::new(1.0, palette.line),
                );

                ui.label(
                    RichText::new("Actions")
                        .strong()
                        .size(FONT_SECTION_HEADER)
                        .color(palette.text),
                );
                ui.add_space(2.0);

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
                    format!("Current: {selected_count} selected")
                };
                ui.label(
                    RichText::new(current_text)
                        .color(palette.muted)
                        .size(FONT_SUB),
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Place ID")
                            .color(palette.muted)
                            .size(FONT_SUB),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let search_resp = icons::matte_button(
                            ui,
                            Vec2::new(20.0, 18.0),
                            Color32::TRANSPARENT,
                            palette.raised,
                            Color32::TRANSPARENT,
                            palette.hover,
                            Some(Icon::Search),
                            palette.muted,
                            "",
                            palette.text,
                            FONT_SUB,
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
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut self.state.quick_join.place_id_input)
                        .margin(Margin::symmetric(6, 4))
                        .font(egui::FontId::proportional(FONT_BODY))
                        .hint_text("e.g. 2753915549"),
                );

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Private Server Link (Optional)")
                        .color(palette.muted)
                        .size(FONT_SUB),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut self.state.quick_join.private_link_input)
                        .password(true)
                        .margin(Margin::symmetric(6, 4))
                        .font(egui::FontId::proportional(FONT_BODY))
                        .hint_text("VIP Link or Link Code"),
                );

                if let Some(err) = &self.state.quick_join.error {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(err)
                            .color(palette.status_error)
                            .size(FONT_SUB),
                    );
                }

                ui.add_space(8.0);

                // Primary split button "Join Place ID" + 24px dropdown segment
                let (join_resp, drop_resp) = icons::split_button(
                    ui,
                    ui.available_width(),
                    28.0,
                    palette,
                    true,
                    Some(Icon::Enter),
                    "Join Place ID",
                    !self.state.quick_join.submitting,
                    smooth,
                    "join_place_split",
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
                                if self.state.ui_prefs.confirm_before_launch {
                                    let label = maybe_place_id
                                        .map_or("Private Server".to_owned(), |id| {
                                            format!("Place {id}")
                                        });
                                    self.state.active_modal = ActiveModal::ConfirmLaunch {
                                        target,
                                        place_id: maybe_place_id,
                                        account_count: targets.len(),
                                        label,
                                    };
                                } else {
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
                            }
                            Err(msg) => {
                                self.state.quick_join.error = Some(msg);
                            }
                        }
                    }
                }

                egui::Popup::menu(&drop_resp).show(|ui| {
                    ui.set_min_width(155.0);
                    if ui
                        .button(RichText::new("Join User").size(FONT_BODY))
                        .clicked()
                    {
                        self.state.active_modal = ActiveModal::JoinUser {
                            user_id_input: String::new(),
                            error: None,
                        };
                        ui.close();
                    }
                    if ui.button(RichText::new("Job ID").size(FONT_BODY)).clicked() {
                        open_advanced_launch = true;
                        ui.close();
                    }
                    if ui
                        .button(RichText::new("Small Server").size(FONT_BODY))
                        .clicked()
                    {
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
                                    self.state.quick_join.error =
                                        Some("Enter a valid numeric Place ID first.".to_owned());
                                }
                            }
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(RichText::new("Save Current Game").size(FONT_BODY))
                        .clicked()
                    {
                        match self.state.quick_join.place_id_input.trim().parse::<u64>() {
                            Ok(place_id) if place_id > 0 => {
                                self.state.quick_join.error = None;
                                self.state.record_recent_place(place_id, None);
                                save_requested = true;
                                let msg = format!("Saved Place {place_id} to Recent games.");
                                self.state.notice = Some(StatusNotice::success(msg.clone()));
                                self.state
                                    .log_activity(NoticeKind::Success, msg, now_unix_secs());
                            }
                            _ => {
                                self.state.quick_join.error =
                                    Some("Enter a valid numeric Place ID to save.".to_owned());
                            }
                        }
                        ui.close();
                    }
                });

                ui.add_space(10.0);
                icons::section_kicker(ui, "RECENT GAMES", palette);
                ui.add_space(2.0);

                let recent_places = self
                    .state
                    .payload
                    .as_ref()
                    .map(|p| p.settings.recent_places.clone())
                    .unwrap_or_default();

                let recent_frame = Frame::new()
                    .fill(palette.input)
                    .stroke(Stroke::new(1.0, palette.line))
                    .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
                    .inner_margin(Margin::same(4));
                let recent_h = (ui.available_height() - 108.0).clamp(60.0, 220.0);

                recent_frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(recent_h);
                    ui.set_max_height(recent_h);

                    if recent_places.is_empty() {
                        ui.label(
                            RichText::new("Launched games appear here.")
                                .color(palette.muted)
                                .size(FONT_SUB),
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
                                        .selectable_label(false, RichText::new(text).size(FONT_SUB))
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

                // Bottom stacked buttons
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if icons::matte_button(
                        ui,
                        Vec2::new(ui.available_width(), 28.0),
                        palette.input,
                        palette.select,
                        palette.line,
                        palette.hover,
                        Some(Icon::Home),
                        palette.muted,
                        "Launch Roblox Home",
                        palette.text,
                        FONT_BODY,
                        false,
                        true,
                        ROUNDING_CONTROL,
                    )
                    .clicked()
                    {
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
                        palette.text
                    } else {
                        palette.muted
                    };
                    if icons::matte_button(
                        ui,
                        Vec2::new(ui.available_width(), 28.0),
                        palette.input,
                        palette.select,
                        palette.line,
                        palette.hover,
                        Some(Icon::Refresh),
                        if can_refresh {
                            palette.muted
                        } else {
                            palette.line
                        },
                        refresh_label,
                        refresh_fg,
                        FONT_BODY,
                        false,
                        can_refresh,
                        ROUNDING_CONTROL,
                    )
                    .clicked()
                    {
                        refresh_clicked = true;
                    }

                    ui.add_space(6.0);

                    let has_single = selected_count == 1;
                    let edit_fg = if has_single {
                        palette.text
                    } else {
                        palette.muted
                    };
                    if icons::matte_button(
                        ui,
                        Vec2::new(ui.available_width(), 28.0),
                        palette.input,
                        palette.select,
                        palette.line,
                        palette.hover,
                        Some(Icon::Pencil),
                        if has_single {
                            palette.muted
                        } else {
                            palette.line
                        },
                        "Edit Note",
                        edit_fg,
                        FONT_BODY,
                        false,
                        has_single,
                        ROUNDING_CONTROL,
                    )
                    .clicked()
                    {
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

    /// Floating `20x20` bottom-right resize grip overlay using `ViewportCommand::BeginResize`.
    fn show_resize_grip(&self, ctx: &Context, palette: &ThemePalette) {
        let screen = ctx.content_rect();
        let grip_rect = Rect::from_min_size(
            Pos2::new(screen.right() - 20.0, screen.bottom() - 20.0),
            Vec2::splat(20.0),
        );
        egui::Area::new(Id::unique("ram_resize_grip"))
            .order(Order::Foreground)
            .fixed_pos(grip_rect.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::drag());
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
                }
                if resp.drag_started() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(
                        ResizeDirection::SouthEast,
                    ));
                }
                icons::paint(
                    ui.painter(),
                    Rect::from_min_size(rect.min + Vec2::splat(2.0), Vec2::splat(16.0)),
                    Icon::Resize,
                    if resp.hovered() || resp.has_focus() {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
            });
    }

    /// Frameless `380x190` startup splash screen with `220ms OutCubic` cross-fade.
    fn show_splash_overlay(&mut self, ctx: &Context, palette: &ThemePalette) {
        if self.state.splash_done || !self.state.ui_prefs.show_loading_screen {
            self.state.splash_done = true;
            return;
        }

        let now = Instant::now();
        // Ensure splash shows briefly even when local vault inspection finishes instantly
        let min_elapsed = now.saturating_duration_since(self.state.splash_started_at);
        let ready = self.state.splash_fade_started_at.is_some()
            && min_elapsed >= Duration::from_millis(550);

        let opacity = if ready {
            let fade_start = self
                .state
                .splash_fade_started_at
                .unwrap_or(now)
                .max(self.state.splash_started_at + Duration::from_millis(550));
            let t = now.saturating_duration_since(fade_start).as_secs_f32() / 0.22;
            if t >= 1.0 {
                self.state.splash_done = true;
                return;
            }
            1.0 - ease_out_cubic(t)
        } else {
            1.0
        };
        ctx.request_repaint();

        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("ram_splash_overlay"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                ui.painter().rect_filled(screen, 0, palette.bg);
                let card = Rect::from_center_size(screen.center(), Vec2::new(380.0, 190.0));
                ui.painter().rect_filled(card, 0, palette.bg);
                ui.painter().rect_stroke(
                    card,
                    0,
                    Stroke::new(1.0, palette.line),
                    StrokeKind::Inside,
                );

                let icon_rect =
                    Rect::from_min_size(card.min + Vec2::new(28.0, 34.0), Vec2::splat(44.0));
                icons::paint_app_icon(ui.painter(), icon_rect, palette.accent, palette.bg);

                let text_x = card.left() + 28.0 + 58.0;
                ui.painter().text(
                    Pos2::new(text_x, card.top() + 44.0),
                    Align2::LEFT_TOP,
                    "Roblox Account Manager",
                    egui::FontId::proportional(FONT_MODAL_TITLE),
                    palette.text,
                );
                ui.painter().text(
                    Pos2::new(text_x, card.top() + 66.0),
                    Align2::LEFT_TOP,
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    egui::FontId::proportional(FONT_MICRO),
                    palette.muted,
                );

                let status = if matches!(self.state.stage, VaultStage::Inspecting) {
                    "Checking encrypted vault..."
                } else {
                    "Ready."
                };
                ui.painter().text(
                    Pos2::new(card.left() + 28.0, card.top() + 118.0),
                    Align2::LEFT_TOP,
                    status,
                    egui::FontId::proportional(FONT_MICRO),
                    palette.muted,
                );

                // 3px progress track with 30%-width indeterminate bar sweeping over 1300ms
                let track =
                    Rect::from_min_size(card.min + Vec2::new(28.0, 150.0), Vec2::new(324.0, 3.0));
                ui.painter()
                    .rect_filled(track, CornerRadius::same(2), palette.line);
                let phase = (now
                    .saturating_duration_since(self.state.splash_started_at)
                    .as_secs_f32()
                    / 1.3)
                    % 1.0;
                let bar_w = track.width() * 0.30;
                let x = track.left() + (track.width() - bar_w) * phase;
                let bar = Rect::from_min_size(
                    Pos2::new(x, track.top()),
                    Vec2::new(bar_w, track.height()),
                );
                ui.painter()
                    .rect_filled(bar, CornerRadius::same(2), palette.accent);
            });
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
        let palette = self.state.active_palette();
        let ctx = ui.ctx().clone();

        // Outer 1px hairline border around the frameless window
        self.show_title_bar(ui, &palette);

        let lock_clicked = self.show_sidebar(ui, &palette);

        if matches!(self.state.stage, VaultStage::Unlocked { .. }) {
            if self.state.active_tab == NavTab::Accounts {
                self.show_actions_panel(ui, &palette);
            }

            let mut dismiss_notice = false;
            if let Some(notice) = self.state.notice.clone() {
                let notice_frame = Frame::new()
                    .fill(palette.input)
                    .inner_margin(Margin::symmetric(WINDOW_MARGIN, 4))
                    .stroke(Stroke::new(1.0, palette.line));
                Panel::bottom("ram_status_bar")
                    .frame(notice_frame)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&notice.message)
                                    .color(palette.notice_color(notice.kind))
                                    .size(FONT_SUB),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Dismiss").clicked() {
                                    dismiss_notice = true;
                                }
                            });
                        });
                    });
            }

            // Page fade-in 0.0 -> 1.0 over 150ms OutCubic
            let fade = if self.state.ui_prefs.smooth_animations {
                let t = self.state.last_tab_switch_at.elapsed().as_secs_f32() / 0.15;
                if t < 1.0 {
                    ctx.request_repaint();
                }
                ease_out_cubic(t)
            } else {
                1.0
            };

            let margin = if self.state.active_tab == NavTab::Settings {
                Margin::ZERO
            } else {
                Margin::same(WINDOW_MARGIN)
            };
            let central_frame = Frame::new().fill(palette.bg).inner_margin(margin);
            CentralPanel::default().frame(central_frame).show(ui, |ui| {
                ui.set_opacity(fade);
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
                        if actions.prefs_save_requested {
                            self.save_ui_prefs();
                        }
                        if actions.open_tiling_tab {
                            self.state.active_tab = NavTab::Tiling;
                            self.state.last_tab_switch_at = Instant::now();
                            self.worker.send(WorkerCommand::RefreshRobloxWindows);
                        }
                        if actions.theme_changed {
                            self.applied_palette = None;
                        }
                        if actions.always_on_top_changed.is_some() {
                            self.applied_always_on_top = None;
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
                if let Some(cmd) = show_confirm_launch_modal(ui, &mut self.state, &palette) {
                    self.worker.send(cmd);
                    self.request_save();
                }
                if show_confirm_wipe_modal(ui, &mut self.state, &palette) {
                    self.worker.send(WorkerCommand::LockVault);
                    let _ = std::fs::remove_file(&self.state.vault_path);
                    self.state.lock();
                    self.state.stage = VaultStage::FirstRun;
                    self.state.notice = Some(StatusNotice::info("All saved vault data wiped."));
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
                .fill(palette.bg)
                .inner_margin(Margin::same(WINDOW_MARGIN));
            CentralPanel::default().frame(central_frame).show(ui, |ui| {
                let cmds = views::unlock::show(ui, &mut self.state, &palette);
                for cmd in cmds {
                    self.worker.send(cmd);
                }
            });
        }

        // Crisp 1px outer border around entire frameless viewport
        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::new(
            Order::Foreground,
            Id::unique("ram_outer_border"),
        ))
        .rect_stroke(
            screen,
            0,
            Stroke::new(1.0, palette.line),
            StrokeKind::Inside,
        );

        self.show_resize_grip(&ctx, &palette);
        self.show_splash_overlay(&ctx, &palette);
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
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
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
                    .color(palette.muted)
                    .size(FONT_SUB),
            );
            ui.add_space(4.0);
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(user_id_input).hint_text("e.g. 123456789"),
            );
            if let Some(err) = error {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(err.as_str())
                        .color(palette.status_error)
                        .size(FONT_SUB),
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

fn show_confirm_launch_modal(
    ui: &mut egui::Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> Option<WorkerCommand> {
    let (target, place_id, account_count, label) = match &state.active_modal {
        ActiveModal::ConfirmLaunch {
            target,
            place_id,
            account_count,
            label,
        } => (target.clone(), *place_id, *account_count, label.clone()),
        _ => return None,
    };

    let mut open = true;
    let mut confirmed = false;
    let mut cancel = false;

    egui::Window::new("Confirm Launch")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(320.0);
            ui.label(
                RichText::new(format!("Launch {account_count} account(s) into {label}?"))
                    .size(FONT_BODY)
                    .color(palette.text),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        Button::new(RichText::new("Launch").color(palette.on_accent()))
                            .fill(palette.accent),
                    )
                    .clicked()
                {
                    confirmed = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if confirmed {
        let targets = state.selected_launch_refs();
        state.quick_join.submitting = true;
        if let Some(pid) = place_id {
            state.record_recent_place(pid, None);
        }
        state.active_modal = ActiveModal::None;
        return Some(WorkerCommand::LaunchAccounts {
            accounts: targets,
            target,
        });
    }
    if !open || cancel {
        state.active_modal = ActiveModal::None;
    }
    None
}

fn show_confirm_wipe_modal(
    ui: &mut egui::Ui,
    state: &mut AppState,
    palette: &ThemePalette,
) -> bool {
    if !matches!(state.active_modal, ActiveModal::ConfirmWipe) {
        return false;
    }

    let mut open = true;
    let mut confirmed = false;
    let mut cancel = false;

    egui::Window::new("Wipe All Data")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(
                RichText::new(
                    "This permanently deletes your local encrypted vault file and clears all saved accounts.",
                )
                .size(FONT_BODY)
                .color(palette.status_error),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        Button::new(RichText::new("Wipe Permanently").color(palette.on_danger))
                            .fill(palette.danger_surface)
                            .stroke(Stroke::new(1.0, palette.status_error)),
                    )
                    .clicked()
                {
                    confirmed = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    if confirmed {
        state.active_modal = ActiveModal::None;
        return true;
    }
    if !open || cancel {
        state.active_modal = ActiveModal::None;
    }
    false
}
