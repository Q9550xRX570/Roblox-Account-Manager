//! Friendly, plain-language first-run vault creation, unlock screen, and restore-from-backup modal.

use egui::{
    Align, Button, Color32, CornerRadius, Frame, Key, Layout, Margin, RichText, Stroke, TextEdit,
    Ui, Window,
};
use ram_core::{ProtectorMode, SecretString, VaultPayload};
use zeroize::Zeroize;

use crate::state::{
    ActiveModal, AppState, RestoreBackupForm, VaultStage, protector_mode_label,
    protector_mode_summary, validate_new_password,
};
use crate::theme::{ALL_THEMES, ROUNDING_CONTROL, ThemePalette, theme_label};
use crate::worker::WorkerCommand;

/// Render the inspecting / first-run / locked vault screen centered inside the window.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> Vec<WorkerCommand> {
    let mut commands = Vec::new();

    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.add_space(40.0);

        palette.card_frame().show(ui, |ui| {
            ui.set_width(470.0);

            ui.horizontal(|ui| {
                ui.heading(
                    RichText::new("Roblox Account Manager")
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("unlock_theme_combo")
                        .width(126.0)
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

            ui.add_space(2.0);
            ui.label(
                RichText::new("Your saved accounts stay encrypted on this PC only.")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.separator();
            ui.add_space(8.0);

            match state.stage {
                VaultStage::Inspecting => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking saved vault...");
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
        RichText::new("Choose how to lock your saved accounts")
            .strong()
            .size(15.0)
            .color(palette.text_primary),
    );
    ui.label(
        RichText::new("You can change this anytime in Settings.")
            .color(palette.text_muted)
            .small(),
    );
    ui.add_space(10.0);

    // Option 1: Windows Account Lock (DPAPI)
    let dpapi_selected = state.unlock_form.selected_mode == ProtectorMode::Dpapi;
    let dpapi_card = Frame::new()
        .fill(if dpapi_selected {
            palette.bg_elevated
        } else {
            palette.bg_canvas
        })
        .stroke(Stroke::new(
            if dpapi_selected { 1.5 } else { 1.0 },
            if dpapi_selected {
                palette.status_online
            } else {
                palette.border_subtle
            },
        ))
        .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
        .inner_margin(Margin::same(10));

    let dpapi_resp = ui
        .add_enabled_ui(state.dpapi_available, |ui| {
            dpapi_card
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.radio_value(
                            &mut state.unlock_form.selected_mode,
                            ProtectorMode::Dpapi,
                            RichText::new("Windows Account Lock (Recommended)").strong(),
                        );
                    });
                    ui.label(
                        RichText::new(protector_mode_summary(ProtectorMode::Dpapi))
                            .color(palette.text_secondary)
                            .small(),
                    );
                })
                .response
                .interact(egui::Sense::click())
        })
        .inner;
    if dpapi_resp.clicked() && state.dpapi_available {
        state.unlock_form.selected_mode = ProtectorMode::Dpapi;
        state.unlock_form.error = None;
        state.unlock_form.clear_secrets();
    }

    if !state.dpapi_available {
        ui.label(
            RichText::new("Not available on this OS — Custom Password is selected.")
                .color(palette.text_muted)
                .small(),
        );
    }

    ui.add_space(8.0);

    // Option 2: Custom Password
    let pw_selected = state.unlock_form.selected_mode == ProtectorMode::Password;
    let pw_card = Frame::new()
        .fill(if pw_selected {
            palette.bg_elevated
        } else {
            palette.bg_canvas
        })
        .stroke(Stroke::new(
            if pw_selected { 1.5 } else { 1.0 },
            if pw_selected {
                palette.accent
            } else {
                palette.border_subtle
            },
        ))
        .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
        .inner_margin(Margin::same(10));

    let pw_resp = pw_card
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.radio_value(
                &mut state.unlock_form.selected_mode,
                ProtectorMode::Password,
                RichText::new("Custom Password").strong(),
            );
            ui.label(
                RichText::new(protector_mode_summary(ProtectorMode::Password))
                    .color(palette.text_secondary)
                    .small(),
            );
        })
        .response
        .interact(egui::Sense::click());
    if pw_resp.clicked() {
        state.unlock_form.selected_mode = ProtectorMode::Password;
        state.unlock_form.error = None;
    }

    ui.add_space(8.0);
    let mut submit = false;

    if state.unlock_form.selected_mode == ProtectorMode::Password {
        ui.label(
            RichText::new("Choose a password (at least 8 characters)")
                .color(palette.text_secondary),
        );
        let pw_input = ui.add_sized(
            [ui.available_width(), 28.0],
            TextEdit::singleline(&mut state.unlock_form.password)
                .password(true)
                .hint_text("Enter password"),
        );
        ui.add_space(4.0);
        ui.label(RichText::new("Repeat password").color(palette.text_secondary));
        let confirm_input = ui.add_sized(
            [ui.available_width(), 28.0],
            TextEdit::singleline(&mut state.unlock_form.confirm_password)
                .password(true)
                .hint_text("Repeat password"),
        );
        if (pw_input.lost_focus() || confirm_input.lost_focus())
            && ui.input(|i| i.key_pressed(Key::Enter))
        {
            submit = true;
        }
    }

    if let Some(err) = &state.unlock_form.error {
        ui.add_space(6.0);
        ui.label(RichText::new(err).color(palette.status_error));
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let btn = Button::new(
            RichText::new("Get Started")
                .strong()
                .color(palette.on_accent()),
        )
        .fill(palette.accent)
        .min_size(egui::vec2(120.0, 32.0));
        if ui.add_enabled(!state.unlock_form.submitting, btn).clicked() {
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
        match state.unlock_form.selected_mode {
            ProtectorMode::Dpapi => {
                if !state.dpapi_available {
                    state.unlock_form.error =
                        Some("Windows Account Lock is unavailable on this OS.".to_owned());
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

    ui.add_space(8.0);
    let details_label = if state.show_crypto_details {
        "Hide technical details"
    } else {
        "Technical details"
    };
    if ui
        .small_button(RichText::new(details_label).color(palette.text_muted))
        .clicked()
    {
        state.show_crypto_details = !state.show_crypto_details;
    }
    if state.show_crypto_details {
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "Encryption: XChaCha20-Poly1305 (RAMV1). Key protection: Windows DPAPI or Argon2id.\nFile: {}",
                state.vault_path.display()
            ))
            .color(palette.text_muted)
            .small(),
        );
    }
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
                .size(15.0)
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
    ui.add_space(4.0);
    ui.label(
        RichText::new(protector_mode_summary(mode))
            .color(palette.text_secondary)
            .small(),
    );
    ui.add_space(8.0);

    let mut submit = false;
    match mode {
        ProtectorMode::Password => {
            ui.label(RichText::new("Password").color(palette.text_secondary));
            let pw_resp = ui.add_sized(
                [ui.available_width(), 28.0],
                TextEdit::singleline(&mut state.unlock_form.password)
                    .password(true)
                    .hint_text("Enter your password to unlock"),
            );
            if pw_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit = true;
            }
        }
        ProtectorMode::Dpapi => {
            if !state.dpapi_available {
                ui.label(
                    RichText::new(
                        "This vault is locked to a Windows user account, which is unavailable on this OS.",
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
            ProtectorMode::Dpapi => "Unlock with Windows",
        };
        let btn = Button::new(RichText::new(label).strong().color(palette.on_accent()))
            .fill(palette.accent)
            .min_size(egui::vec2(120.0, 32.0));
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

    Window::new("Restore Backup")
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
                [ui.available_width(), 26.0],
                TextEdit::singleline(&mut form.path).hint_text("C:\\path\\to\\backup.ramv1"),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Backup password")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 26.0],
                TextEdit::singleline(&mut form.backup_password)
                    .password(true)
                    .hint_text("Password used when exporting the backup"),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Lock restored accounts with")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.horizontal(|ui| {
                ui.add_enabled_ui(dpapi_available, |ui| {
                    ui.radio_value(
                        &mut form.target_mode,
                        ProtectorMode::Dpapi,
                        "Windows Account Lock",
                    );
                });
                ui.radio_value(
                    &mut form.target_mode,
                    ProtectorMode::Password,
                    "Custom Password",
                );
            });
            if form.target_mode == ProtectorMode::Password {
                ui.add_sized(
                    [ui.available_width(), 26.0],
                    TextEdit::singleline(&mut form.vault_password)
                        .password(true)
                        .hint_text("New password (min. 8 characters)"),
                );
                ui.add_sized(
                    [ui.available_width(), 26.0],
                    TextEdit::singleline(&mut form.vault_password_confirm)
                        .password(true)
                        .hint_text("Repeat new password"),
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
                        form.error = Some("Backup password is required.".to_owned());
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
