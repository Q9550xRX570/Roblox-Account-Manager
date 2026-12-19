//! Settings modal: theme switcher, crypto mode migration, encrypted backup export/import,
//! opt-in multi-instance toggle, idle auto-lock minutes, row density, and data folder reveal.

use std::path::PathBuf;

use egui::{Button, DragValue, RichText, ScrollArea, TextEdit, Ui, Window};
use ram_core::{ProtectorMode, SecretString};
use zeroize::Zeroize;

use crate::platform::reveal_data_folder;
use crate::state::{
    ActiveModal, AppState, StatusNotice, VaultStage, protector_mode_label, validate_new_password,
};
use crate::theme::{ALL_THEMES, ThemePalette, theme_label};
use crate::worker::WorkerCommand;

/// Actions returned from the settings modal.
#[derive(Debug, Default)]
pub struct SettingsActions {
    pub commands: Vec<WorkerCommand>,
    pub save_requested: bool,
    pub copy_text: Option<String>,
}

/// Render the settings modal if currently open.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> SettingsActions {
    let mut actions = SettingsActions::default();
    if !matches!(state.active_modal, ActiveModal::Settings) {
        return actions;
    }

    let mut open = true;
    let mut close_clicked = false;
    let current_mode = match state.stage {
        VaultStage::Unlocked { mode } | VaultStage::Locked { mode } => mode,
        VaultStage::FirstRun | VaultStage::Inspecting => ProtectorMode::Password,
    };

    Window::new("Settings")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(500.0);
            ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                // Appearance
                section_heading(ui, "Appearance", palette);
                ui.horizontal(|ui| {
                    ui.label("Theme:");
                    for theme in ALL_THEMES {
                        if ui
                            .selectable_label(state.current_theme() == theme, theme_label(theme))
                            .clicked()
                        {
                            state.set_theme(theme);
                            actions.save_requested = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Table density:");
                    if ui
                        .selectable_label(
                            state.density == crate::state::RowDensity::Compact,
                            "Compact (28px)",
                        )
                        .clicked()
                    {
                        state.density = crate::state::RowDensity::Compact;
                    }
                    if ui
                        .selectable_label(
                            state.density == crate::state::RowDensity::Comfortable,
                            "Comfortable (34px)",
                        )
                        .clicked()
                    {
                        state.density = crate::state::RowDensity::Comfortable;
                    }
                });

                ui.add_space(6.0);
                ui.separator();

                // Security & Behavior
                section_heading(ui, "Security & Behavior", palette);
                if let Some(payload) = &mut state.payload {
                    ui.horizontal(|ui| {
                        ui.label("Idle auto-lock (minutes, 0 = disabled):");
                        if ui
                            .add(DragValue::new(&mut payload.settings.auto_lock_minutes).range(0..=1440))
                            .changed()
                        {
                            state.dirty = true;
                            actions.save_requested = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Presence auto-refresh (seconds, 0 = manual only):");
                        if ui
                            .add(
                                DragValue::new(&mut payload.settings.presence_poll_seconds)
                                    .range(0..=3600),
                            )
                            .changed()
                        {
                            state.dirty = true;
                            actions.save_requested = true;
                            state.presence.schedule_next_poll(
                                std::time::Instant::now(),
                                payload.settings.presence_poll_seconds,
                            );
                        }
                    });
                    let mut multi_changed_to: Option<bool> = None;
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(
                                &mut payload.settings.multi_instance_enabled,
                                "Enable opt-in Multi-Instance mode (benign ROBLOX_singletonMutex hold)",
                            )
                            .changed()
                        {
                            state.dirty = true;
                            actions.save_requested = true;
                            multi_changed_to = Some(payload.settings.multi_instance_enabled);
                        }
                        let badge_color = match state.multi_instance_status {
                            crate::state::MultiInstanceStatus::Active => palette.status_online,
                            crate::state::MultiInstanceStatus::AlreadyRunning => {
                                palette.status_warning
                            }
                            crate::state::MultiInstanceStatus::Unavailable(_) => {
                                palette.status_error
                            }
                            crate::state::MultiInstanceStatus::Acquiring => palette.accent,
                            crate::state::MultiInstanceStatus::Disabled => palette.text_muted,
                        };
                        palette.pill_frame(badge_color).show(ui, |ui| {
                            ui.label(
                                RichText::new(state.multi_instance_status.label())
                                    .color(badge_color)
                                    .small(),
                            );
                        });
                    });
                    if let Some(enabled) = multi_changed_to {
                        state.multi_instance_status = if enabled {
                            crate::state::MultiInstanceStatus::Acquiring
                        } else {
                            crate::state::MultiInstanceStatus::Disabled
                        };
                        actions
                            .commands
                            .push(WorkerCommand::SetMultiInstance { enabled });
                    }
                    if let crate::state::MultiInstanceStatus::Unavailable(ref reason) =
                        state.multi_instance_status
                    {
                        ui.label(
                            RichText::new(format!("Multi-instance unavailable: {reason}"))
                                .color(palette.status_error)
                                .small(),
                        );
                    }
                    ui.label(
                        RichText::new(
                            "Multi-instance holds a user-mode named mutex before Roblox launches. Zero process injection or memory access.",
                        )
                        .color(palette.text_muted)
                        .small(),
                    );
                }

                ui.add_space(6.0);
                ui.separator();

                // Vault Key Protection Migration
                section_heading(ui, "Vault Protection Mode", palette);
                ui.horizontal(|ui| {
                    ui.label("Current mode:");
                    palette.pill_frame(palette.accent).show(ui, |ui| {
                        ui.label(
                            RichText::new(protector_mode_label(current_mode))
                                .color(palette.accent)
                                .small(),
                        );
                    });
                });
                ui.add_space(4.0);

                ui.label(
                    RichText::new(match current_mode {
                        ProtectorMode::Dpapi => "Migrate DPAPI -> Master Password (re-wraps DEK without re-encrypting payload):",
                        ProtectorMode::Password => "Rotate Master Password (re-wraps DEK with a fresh salt):",
                    })
                    .color(palette.text_secondary)
                    .small(),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.new_password)
                        .password(true)
                        .hint_text("New master password (min. 8 characters)"),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.confirm_new_password)
                        .password(true)
                        .hint_text("Confirm new master password"),
                );
                ui.horizontal(|ui| {
                    let migrate_label = match current_mode {
                        ProtectorMode::Dpapi => "Switch to Master Password",
                        ProtectorMode::Password => "Update Master Password",
                    };
                    if ui
                        .add_enabled(!state.settings_form.busy, Button::new(migrate_label))
                        .clicked()
                    {
                        match validate_new_password(
                            &state.settings_form.new_password,
                            &state.settings_form.confirm_new_password,
                        ) {
                            Ok(()) => {
                                let pw = SecretString::new(std::mem::take(
                                    &mut state.settings_form.new_password,
                                ));
                                state.settings_form.confirm_new_password.zeroize();
                                state.settings_form.busy = true;
                                state.settings_form.feedback = None;
                                actions
                                    .commands
                                    .push(WorkerCommand::MigrateToPassword { new_password: pw });
                            }
                            Err(msg) => {
                                state.settings_form.feedback = Some(StatusNotice::error(msg));
                            }
                        }
                    }

                    if current_mode == ProtectorMode::Password {
                        let dpapi_btn = Button::new("Switch to Windows DPAPI");
                        if ui
                            .add_enabled(
                                !state.settings_form.busy && state.dpapi_available,
                                dpapi_btn,
                            )
                            .clicked()
                        {
                            state.settings_form.clear_secrets();
                            state.settings_form.busy = true;
                            state.settings_form.feedback = None;
                            actions.commands.push(WorkerCommand::MigrateToDpapi);
                        }
                    }
                });
                if current_mode == ProtectorMode::Password && !state.dpapi_available {
                    ui.label(
                        RichText::new(
                            "Switching to Windows DPAPI is disabled because DPAPI is unavailable on this OS/build.",
                        )
                        .color(palette.text_muted)
                        .small(),
                    );
                }

                ui.add_space(6.0);
                ui.separator();

                // Encrypted Backup Export
                section_heading(ui, "Encrypted Backup Export", palette);
                ui.label(
                    RichText::new("Exports a portable RAMV1 backup encrypted with Argon2id and a fresh DEK.")
                        .color(palette.text_muted)
                        .small(),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.backup_export_path)
                        .hint_text("Output path for .ramv1 backup"),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.backup_export_password)
                        .password(true)
                        .hint_text("Backup passphrase (min. 8 characters)"),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.backup_export_confirm)
                        .password(true)
                        .hint_text("Confirm backup passphrase"),
                );
                if ui
                    .add_enabled(!state.settings_form.busy, Button::new("Export Encrypted Backup"))
                    .clicked()
                {
                    let path = state.settings_form.backup_export_path.trim().to_owned();
                    if path.is_empty() {
                        state.settings_form.feedback =
                            Some(StatusNotice::error("Backup export path is required."));
                    } else if let Err(msg) = validate_new_password(
                        &state.settings_form.backup_export_password,
                        &state.settings_form.backup_export_confirm,
                    ) {
                        state.settings_form.feedback = Some(StatusNotice::error(msg));
                    } else if let Some(payload) = state.payload.clone() {
                        let pw = SecretString::new(std::mem::take(
                            &mut state.settings_form.backup_export_password,
                        ));
                        state.settings_form.backup_export_confirm.zeroize();
                        state.settings_form.busy = true;
                        state.settings_form.feedback = None;
                        actions.commands.push(WorkerCommand::ExportBackup {
                            path: PathBuf::from(path),
                            payload,
                            password: pw,
                        });
                    }
                }

                ui.add_space(6.0);
                ui.separator();

                // Encrypted Backup Import
                section_heading(ui, "Encrypted Backup Import", palette);
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.backup_import_path)
                        .hint_text("Path to .ramv1 backup file"),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut state.settings_form.backup_import_password)
                        .password(true)
                        .hint_text("Backup passphrase"),
                );
                ui.checkbox(
                    &mut state.settings_form.backup_import_replace,
                    "Replace current vault contents (unchecked = merge by User ID)",
                );
                if ui
                    .add_enabled(!state.settings_form.busy, Button::new("Import Encrypted Backup"))
                    .clicked()
                {
                    let path = state.settings_form.backup_import_path.trim().to_owned();
                    if path.is_empty() {
                        state.settings_form.feedback =
                            Some(StatusNotice::error("Backup import path is required."));
                    } else if state.settings_form.backup_import_password.is_empty() {
                        state.settings_form.feedback =
                            Some(StatusNotice::error("Backup passphrase is required."));
                    } else {
                        let pw = SecretString::new(std::mem::take(
                            &mut state.settings_form.backup_import_password,
                        ));
                        let replace = state.settings_form.backup_import_replace;
                        state.settings_form.busy = true;
                        state.settings_form.feedback = None;
                        actions.commands.push(WorkerCommand::ImportBackup {
                            path: PathBuf::from(path),
                            password: pw,
                            replace,
                        });
                    }
                }

                ui.add_space(6.0);
                ui.separator();

                // Data Folder
                section_heading(ui, "Data Folder", palette);
                ui.label(
                    RichText::new(state.data_dir.display().to_string())
                        .monospace()
                        .color(palette.text_secondary)
                        .small(),
                );
                ui.horizontal(|ui| {
                    if ui.button("Open Data Folder").clicked() {
                        match reveal_data_folder(&state.data_dir) {
                            Ok(()) => {
                                state.settings_form.feedback =
                                    Some(StatusNotice::info("Opened data folder."));
                            }
                            Err(err) => {
                                state.settings_form.feedback = Some(StatusNotice::error(err));
                            }
                        }
                    }
                    if ui.button("Copy Path").clicked() {
                        actions.copy_text = Some(state.data_dir.display().to_string());
                        state.settings_form.feedback =
                            Some(StatusNotice::info("Copied data folder path."));
                    }
                });

                if let Some(feedback) = &state.settings_form.feedback {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&feedback.message)
                            .color(palette.notice_color(feedback.kind))
                            .small(),
                    );
                }

                if state.settings_form.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Processing...").color(palette.text_secondary).small());
                    });
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
            });
        });

    if !open || close_clicked {
        state.settings_form.clear_secrets();
        state.settings_form.feedback = None;
        state.active_modal = ActiveModal::None;
    }

    actions
}

fn section_heading(ui: &mut Ui, title: &str, palette: &ThemePalette) {
    ui.label(RichText::new(title).strong().color(palette.text_primary));
    ui.add_space(2.0);
}
