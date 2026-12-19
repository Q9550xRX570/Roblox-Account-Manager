//! First-run vault creation, unlock screen, and restore-from-backup modal.

use egui::{Align, Button, Color32, Key, Layout, RichText, TextEdit, Ui, Window};
use ram_core::{ProtectorMode, SecretString, VaultPayload};
use zeroize::Zeroize;

use crate::state::{
    ActiveModal, AppState, RestoreBackupForm, VaultStage, protector_mode_label,
    validate_new_password,
};
use crate::theme::{ALL_THEMES, ThemePalette, theme_label};
use crate::worker::WorkerCommand;

/// Render the inspecting / first-run / locked vault screen centered inside the panel.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> Vec<WorkerCommand> {
    let mut commands = Vec::new();

    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.add_space(48.0);

        palette.card_frame().show(ui, |ui| {
            ui.set_width(440.0);

            ui.horizontal(|ui| {
                ui.heading(RichText::new("Roblox Account Manager").color(palette.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("unlock_theme_combo")
                        .width(120.0)
                        .selected_text(theme_label(state.current_theme()))
                        .show_ui(ui, |ui| {
                            for theme in ALL_THEMES {
                                if ui
                                    .selectable_label(
                                        state.current_theme() == theme,
                                        theme_label(theme),
                                    )
                                    .clicked()
                                {
                                    state.set_theme(theme);
                                }
                            }
                        });
                });
            });

            ui.add_space(4.0);
            ui.label(
                RichText::new("Encrypted local account vault (XChaCha20-Poly1305 / RAMV1)")
                    .color(palette.text_muted)
                    .small(),
            );
            ui.separator();
            ui.add_space(6.0);

            match state.stage {
                VaultStage::Inspecting => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking local vault...");
                    });
                }
                VaultStage::FirstRun => {
                    show_first_run(ui, state, palette, &mut commands);
                }
                VaultStage::Locked { mode } => {
                    show_locked(ui, state, palette, mode, &mut commands);
                }
                VaultStage::Unlocked { .. } => {}
            }
        });
    });

    if matches!(state.active_modal, ActiveModal::RestoreBackup(_)) {
        show_restore_modal(ui, state, palette, &mut commands);
    }

    commands
}

fn show_first_run(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    commands: &mut Vec<WorkerCommand>,
) {
    ui.label(
        RichText::new("Create your encrypted vault")
            .strong()
            .color(palette.text_primary),
    );
    ui.label(
        RichText::new("Choose how to wrap your vault key. You can switch modes later in Settings.")
            .color(palette.text_secondary)
            .small(),
    );
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        let dpapi_enabled = state.dpapi_available;
        ui.add_enabled_ui(dpapi_enabled, |ui| {
            let resp = ui.radio_value(
                &mut state.unlock_form.selected_mode,
                ProtectorMode::Dpapi,
                "Windows DPAPI (default)",
            );
            if resp.clicked() {
                state.unlock_form.error = None;
                state.unlock_form.clear_secrets();
            }
        });
        let resp = ui.radio_value(
            &mut state.unlock_form.selected_mode,
            ProtectorMode::Password,
            "Master Password (Argon2id)",
        );
        if resp.clicked() {
            state.unlock_form.error = None;
        }
    });

    if !state.dpapi_available {
        ui.label(
            RichText::new(
                "Windows DPAPI is unavailable on this OS/build; Master Password mode is selected.",
            )
            .color(palette.text_muted)
            .small(),
        );
    }

    ui.add_space(8.0);
    let mut submit = false;

    if state.unlock_form.selected_mode == ProtectorMode::Password {
        ui.label(
            RichText::new("Master password (min. 8 characters)").color(palette.text_secondary),
        );
        let pw_resp = ui.add_sized(
            [ui.available_width(), 26.0],
            TextEdit::singleline(&mut state.unlock_form.password)
                .password(true)
                .hint_text("Enter master password"),
        );
        ui.add_space(4.0);
        ui.label(RichText::new("Confirm master password").color(palette.text_secondary));
        let confirm_resp = ui.add_sized(
            [ui.available_width(), 26.0],
            TextEdit::singleline(&mut state.unlock_form.confirm_password)
                .password(true)
                .hint_text("Re-enter master password"),
        );
        if (pw_resp.lost_focus() || confirm_resp.lost_focus())
            && ui.input(|i| i.key_pressed(Key::Enter))
        {
            submit = true;
        }
    } else {
        ui.label(
            RichText::new(
                "Your vault key will be protected by your Windows user account via DPAPI. No password is required on unlock.",
            )
            .color(palette.text_secondary)
            .small(),
        );
    }

    if let Some(err) = &state.unlock_form.error {
        ui.add_space(6.0);
        ui.label(RichText::new(err).color(palette.status_error));
    }

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let btn = Button::new(RichText::new("Create Vault").color(palette.on_accent()))
            .fill(palette.accent);
        if ui.add_enabled(!state.unlock_form.submitting, btn).clicked() {
            submit = true;
        }
        if state.unlock_form.submitting {
            ui.spinner();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Restore from backup...").clicked() {
                state.active_modal =
                    ActiveModal::RestoreBackup(RestoreBackupForm::new(state.dpapi_available));
            }
        });
    });

    if submit && !state.unlock_form.submitting {
        match state.unlock_form.selected_mode {
            ProtectorMode::Dpapi => {
                if !state.dpapi_available {
                    state.unlock_form.error =
                        Some("Windows DPAPI is unavailable on this platform.".to_owned());
                } else {
                    state.unlock_form.error = None;
                    state.unlock_form.submitting = true;
                    let mut initial_payload = VaultPayload::default();
                    initial_payload.settings.theme = state.current_theme();
                    commands.push(WorkerCommand::CreateVault {
                        mode: ProtectorMode::Dpapi,
                        password: None,
                        initial_payload,
                    });
                }
            }
            ProtectorMode::Password => {
                match validate_new_password(
                    &state.unlock_form.password,
                    &state.unlock_form.confirm_password,
                ) {
                    Ok(()) => {
                        let pw = SecretString::new(std::mem::take(&mut state.unlock_form.password));
                        state.unlock_form.confirm_password.zeroize();
                        state.unlock_form.error = None;
                        state.unlock_form.submitting = true;
                        let mut initial_payload = VaultPayload::default();
                        initial_payload.settings.theme = state.current_theme();
                        commands.push(WorkerCommand::CreateVault {
                            mode: ProtectorMode::Password,
                            password: Some(pw),
                            initial_payload,
                        });
                    }
                    Err(msg) => {
                        state.unlock_form.error = Some(msg.to_owned());
                    }
                }
            }
        }
    }

    ui.add_space(6.0);
    ui.label(
        RichText::new(format!("Vault path: {}", state.vault_path.display()))
            .color(palette.text_muted)
            .small(),
    );
}

fn show_locked(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    mode: ProtectorMode,
    commands: &mut Vec<WorkerCommand>,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Vault locked")
                .strong()
                .color(palette.text_primary),
        );
        palette.pill_frame(palette.accent).show(ui, |ui| {
            ui.label(
                RichText::new(protector_mode_label(mode))
                    .color(palette.accent)
                    .small(),
            );
        });
    });
    ui.add_space(8.0);

    let mut submit = false;
    match mode {
        ProtectorMode::Password => {
            ui.label(RichText::new("Master password").color(palette.text_secondary));
            let pw_resp = ui.add_sized(
                [ui.available_width(), 26.0],
                TextEdit::singleline(&mut state.unlock_form.password)
                    .password(true)
                    .hint_text("Enter master password to unlock"),
            );
            if pw_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit = true;
            }
        }
        ProtectorMode::Dpapi => {
            if state.dpapi_available {
                ui.label(
                    RichText::new("Click below to unlock with your Windows DPAPI credentials.")
                        .color(palette.text_secondary)
                        .small(),
                );
            } else {
                ui.label(
                    RichText::new(
                        "This vault uses Windows DPAPI, which is unavailable on this OS/build.",
                    )
                    .color(palette.status_warning)
                    .small(),
                );
            }
        }
    }

    if let Some(err) = &state.unlock_form.error {
        ui.add_space(6.0);
        ui.label(RichText::new(err).color(palette.status_error));
    }

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let can_unlock = !state.unlock_form.submitting
            && (mode == ProtectorMode::Password || state.dpapi_available);
        let label = match mode {
            ProtectorMode::Password => "Unlock",
            ProtectorMode::Dpapi => "Unlock with DPAPI",
        };
        let btn = Button::new(RichText::new(label).color(palette.on_accent())).fill(palette.accent);
        if ui.add_enabled(can_unlock, btn).clicked() {
            submit = true;
        }
        if state.unlock_form.submitting {
            ui.spinner();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Restore backup...").clicked() {
                state.active_modal =
                    ActiveModal::RestoreBackup(RestoreBackupForm::new(state.dpapi_available));
            }
        });
    });

    if submit && !state.unlock_form.submitting {
        match mode {
            ProtectorMode::Password => {
                if state.unlock_form.password.is_empty() {
                    state.unlock_form.error = Some("Password must not be empty.".to_owned());
                } else {
                    let pw = SecretString::new(std::mem::take(&mut state.unlock_form.password));
                    state.unlock_form.error = None;
                    state.unlock_form.submitting = true;
                    commands.push(WorkerCommand::UnlockVault {
                        mode: ProtectorMode::Password,
                        password: Some(pw),
                    });
                }
            }
            ProtectorMode::Dpapi => {
                state.unlock_form.error = None;
                state.unlock_form.submitting = true;
                commands.push(WorkerCommand::UnlockVault {
                    mode: ProtectorMode::Dpapi,
                    password: None,
                });
            }
        }
    }

    if let Some(notice) = &state.notice {
        ui.add_space(6.0);
        let color: Color32 = palette.notice_color(notice.kind);
        ui.label(RichText::new(&notice.message).color(color).small());
    }
}

fn show_restore_modal(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    commands: &mut Vec<WorkerCommand>,
) {
    let mut open = true;
    let mut close_now = false;
    let dpapi_available = state.dpapi_available;

    Window::new("Restore Encrypted Backup")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            let ActiveModal::RestoreBackup(form) = &mut state.active_modal else {
                return;
            };
            ui.set_width(420.0);
            ui.label(
                RichText::new("Backup file path (.ramv1)")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut form.path).hint_text("/path/to/ram-backup.ramv1"),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Backup passphrase")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut form.backup_password)
                    .password(true)
                    .hint_text("Enter backup passphrase"),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Protection mode for restored vault")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.horizontal(|ui| {
                ui.add_enabled_ui(dpapi_available, |ui| {
                    ui.radio_value(&mut form.target_mode, ProtectorMode::Dpapi, "Windows DPAPI");
                });
                ui.radio_value(
                    &mut form.target_mode,
                    ProtectorMode::Password,
                    "Master Password",
                );
            });
            if form.target_mode == ProtectorMode::Password {
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut form.vault_password)
                        .password(true)
                        .hint_text("New vault master password"),
                );
                ui.add_sized(
                    [ui.available_width(), 24.0],
                    TextEdit::singleline(&mut form.vault_password_confirm)
                        .password(true)
                        .hint_text("Confirm new vault master password"),
                );
            }
            if let Some(err) = &form.error {
                ui.label(RichText::new(err).color(palette.status_error).small());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let restore_btn = Button::new(RichText::new("Restore").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui.add_enabled(!form.submitting, restore_btn).clicked() {
                    let path = form.path.trim();
                    if path.is_empty() {
                        form.error = Some("Backup file path is required.".to_owned());
                    } else if form.backup_password.is_empty() {
                        form.error = Some("Backup passphrase is required.".to_owned());
                    } else if form.target_mode == ProtectorMode::Password {
                        if let Err(msg) = validate_new_password(
                            &form.vault_password,
                            &form.vault_password_confirm,
                        ) {
                            form.error = Some(msg.to_owned());
                        } else {
                            let backup_pw =
                                SecretString::new(std::mem::take(&mut form.backup_password));
                            let vault_pw =
                                SecretString::new(std::mem::take(&mut form.vault_password));
                            form.vault_password_confirm.zeroize();
                            form.error = None;
                            form.submitting = true;
                            commands.push(WorkerCommand::RestoreBackupIntoNewVault {
                                backup_path: std::path::PathBuf::from(path),
                                backup_password: backup_pw,
                                mode: ProtectorMode::Password,
                                vault_password: Some(vault_pw),
                            });
                        }
                    } else {
                        let backup_pw =
                            SecretString::new(std::mem::take(&mut form.backup_password));
                        form.error = None;
                        form.submitting = true;
                        commands.push(WorkerCommand::RestoreBackupIntoNewVault {
                            backup_path: std::path::PathBuf::from(path),
                            backup_password: backup_pw,
                            mode: ProtectorMode::Dpapi,
                            vault_password: None,
                        });
                    }
                }
                if ui.button("Cancel").clicked() {
                    close_now = true;
                }
            });
        });

    if !open || close_now {
        if let ActiveModal::RestoreBackup(form) = &mut state.active_modal {
            form.clear_secrets();
        }
        state.active_modal = ActiveModal::None;
    }
}
