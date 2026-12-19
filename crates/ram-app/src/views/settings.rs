//! Full-page Settings tab: theme switcher, plain-language encryption settings,
//! encrypted backups, auto-lock timer, refresh interval, and data folder access.

use std::path::PathBuf;

use egui::{Button, DragValue, RichText, ScrollArea, TextEdit, Ui};
use ram_core::{ProtectorMode, SecretString};
use zeroize::Zeroize;

use crate::platform::reveal_data_folder;
use crate::state::{
    AppState, RowDensity, StatusNotice, VaultStage, protector_mode_label, protector_mode_summary,
    validate_new_password,
};
use crate::theme::{ALL_THEMES, ThemePalette, theme_label};
use crate::worker::WorkerCommand;

/// Actions returned from the settings view.
#[derive(Debug, Default)]
pub struct SettingsActions {
    pub commands: Vec<WorkerCommand>,
    pub save_requested: bool,
    pub copy_text: Option<String>,
}

/// Render the Settings tab inline inside the central panel.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> SettingsActions {
    let mut actions = SettingsActions::default();

    let current_mode = match state.stage {
        VaultStage::Unlocked { mode } | VaultStage::Locked { mode } => mode,
        VaultStage::FirstRun | VaultStage::Inspecting => ProtectorMode::Password,
    };

    ui.heading(
        RichText::new("Settings")
            .strong()
            .size(18.0)
            .color(palette.text_primary),
    );
    ui.add_space(8.0);

    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Appearance
            palette.card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_heading(ui, "Appearance", palette);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Theme:").color(palette.text_secondary));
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
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Row spacing:").color(palette.text_secondary));
                    if ui
                        .selectable_label(state.density == RowDensity::Compact, "Compact")
                        .clicked()
                    {
                        state.density = RowDensity::Compact;
                    }
                    if ui
                        .selectable_label(state.density == RowDensity::Comfortable, "Comfortable")
                        .clicked()
                    {
                        state.density = RowDensity::Comfortable;
                    }
                });
            });

            ui.add_space(8.0);

            // Auto-Lock & Refresh
            palette.card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_heading(ui, "Behavior", palette);
                if let Some(payload) = &mut state.payload {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Auto-lock after idle (minutes, 0 = off):")
                                .color(palette.text_secondary),
                        );
                        if ui
                            .add(
                                DragValue::new(&mut payload.settings.auto_lock_minutes)
                                    .range(0..=1440),
                            )
                            .changed()
                        {
                            state.dirty = true;
                            actions.save_requested = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Refresh online status every (seconds, 0 = manual):")
                                .color(palette.text_secondary),
                        );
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
                }
            });

            ui.add_space(8.0);

            // Plain-language Account Lock / Encryption
            palette.card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_heading(ui, "How Your Accounts Are Locked", palette);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Current lock:").color(palette.text_secondary));
                    let badge_color = match current_mode {
                        ProtectorMode::Dpapi => palette.status_online,
                        ProtectorMode::Password => palette.accent,
                    };
                    palette.pill_frame(badge_color).show(ui, |ui| {
                        ui.label(
                            RichText::new(protector_mode_label(current_mode))
                                .color(badge_color)
                                .small(),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(protector_mode_summary(current_mode))
                        .color(palette.text_secondary)
                        .small(),
                );
                ui.add_space(8.0);

                let pw_heading = match current_mode {
                    ProtectorMode::Dpapi => "Switch to a Custom Password:",
                    ProtectorMode::Password => "Change your password:",
                };
                ui.label(RichText::new(pw_heading).color(palette.text_primary).small());
                ui.add_sized(
                    [ui.available_width().min(360.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.new_password)
                        .password(true)
                        .hint_text("New password (at least 8 characters)"),
                );
                ui.add_sized(
                    [ui.available_width().min(360.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.confirm_new_password)
                        .password(true)
                        .hint_text("Repeat new password"),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let migrate_label = match current_mode {
                        ProtectorMode::Dpapi => "Use Custom Password",
                        ProtectorMode::Password => "Update Password",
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
                        let dpapi_btn = Button::new("Switch to Windows Account Lock");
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

                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Under the hood, saved accounts are always encrypted with XChaCha20-Poly1305. Switching modes keeps all your accounts intact.",
                    )
                    .color(palette.text_muted)
                    .small(),
                );
            });

            ui.add_space(8.0);

            // Backups
            palette.card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_heading(ui, "Backups", palette);
                ui.label(
                    RichText::new(
                        "Export a password-protected backup file you can move to another PC.",
                    )
                    .color(palette.text_secondary)
                    .small(),
                );
                ui.add_space(4.0);
                ui.add_sized(
                    [ui.available_width().min(440.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.backup_export_path)
                        .hint_text("Output path for .ramv1 backup"),
                );
                ui.add_sized(
                    [ui.available_width().min(360.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.backup_export_password)
                        .password(true)
                        .hint_text("Backup password (at least 8 characters)"),
                );
                ui.add_sized(
                    [ui.available_width().min(360.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.backup_export_confirm)
                        .password(true)
                        .hint_text("Repeat backup password"),
                );
                if ui
                    .add_enabled(!state.settings_form.busy, Button::new("Export Backup"))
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

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Import a backup file:")
                        .color(palette.text_primary)
                        .small(),
                );
                ui.add_sized(
                    [ui.available_width().min(440.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.backup_import_path)
                        .hint_text("Path to .ramv1 backup file"),
                );
                ui.add_sized(
                    [ui.available_width().min(360.0), 26.0],
                    TextEdit::singleline(&mut state.settings_form.backup_import_password)
                        .password(true)
                        .hint_text("Backup password"),
                );
                ui.checkbox(
                    &mut state.settings_form.backup_import_replace,
                    "Replace current list (unchecked = merge accounts)",
                );
                if ui
                    .add_enabled(!state.settings_form.busy, Button::new("Import Backup"))
                    .clicked()
                {
                    let path = state.settings_form.backup_import_path.trim().to_owned();
                    if path.is_empty() {
                        state.settings_form.feedback =
                            Some(StatusNotice::error("Backup import path is required."));
                    } else if state.settings_form.backup_import_password.is_empty() {
                        state.settings_form.feedback =
                            Some(StatusNotice::error("Backup password is required."));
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
            });

            ui.add_space(8.0);

            // Data Folder
            palette.card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_heading(ui, "Data Folder", palette);
                ui.label(
                    RichText::new(state.data_dir.display().to_string())
                        .monospace()
                        .color(palette.text_secondary)
                        .small(),
                );
                ui.add_space(4.0);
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
            });

            if let Some(feedback) = &state.settings_form.feedback {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(&feedback.message)
                        .color(palette.notice_color(feedback.kind))
                        .small(),
                );
            }

            if state.settings_form.busy {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Processing...")
                            .color(palette.text_secondary)
                            .small(),
                    );
                });
            }
        });

    actions
}

fn section_heading(ui: &mut Ui, title: &str, palette: &ThemePalette) {
    ui.label(
        RichText::new(title)
            .strong()
            .size(14.0)
            .color(palette.text_primary),
    );
    ui.add_space(4.0);
}
