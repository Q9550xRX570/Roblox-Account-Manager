//! One-click and batch Launch dialog supporting `PlaceId`, optional `JobId`,
//! and private/VIP server links parsed via `ram_roblox::parse_private_server_link`.
//!
//! Security invariant: private server link codes are masked in the UI input, redacted in
//! `Debug`, and zeroized immediately on submit or close.

use egui::{Button, RichText, ScrollArea, TextEdit, Ui, Window};

use crate::state::{ActiveModal, AppState, LaunchMode};
use crate::theme::ThemePalette;
use crate::worker::WorkerCommand;

/// Render the Launch modal if currently open, returning any worker commands to dispatch.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> Vec<WorkerCommand> {
    let mut commands = Vec::new();
    if !matches!(state.active_modal, ActiveModal::Launch) {
        return commands;
    }

    let mut open = true;
    let mut close_clicked = false;

    let title = if state.launch_form.targets.len() == 1 {
        format!("Launch @{}", state.launch_form.targets[0].username)
    } else {
        format!(
            "Batch Launch ({} accounts)",
            state.launch_form.targets.len()
        )
    };

    Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(430.0);

            if state.launch_form.targets.is_empty() {
                ui.label(
                    RichText::new("Select one or more accounts to launch.")
                        .color(palette.text_secondary),
                );
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
                return;
            }

            // Target accounts summary
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Accounts:").color(palette.text_muted).small());
                for (idx, acct) in state.launch_form.targets.iter().enumerate() {
                    if idx >= 6 {
                        let remaining = state.launch_form.targets.len() - idx;
                        ui.label(
                            RichText::new(format!("+{remaining} more"))
                                .color(palette.text_secondary)
                                .small(),
                        );
                        break;
                    }
                    palette.pill_frame(palette.accent).show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("@{}", acct.username))
                                .color(palette.accent)
                                .small(),
                        );
                    });
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        state.launch_form.mode == LaunchMode::Place,
                        "Place / Job ID",
                    )
                    .clicked()
                {
                    state.launch_form.mode = LaunchMode::Place;
                    state.launch_form.error = None;
                }
                if ui
                    .selectable_label(
                        state.launch_form.mode == LaunchMode::PrivateServerLink,
                        "Private / VIP Server Link",
                    )
                    .clicked()
                {
                    state.launch_form.mode = LaunchMode::PrivateServerLink;
                    state.launch_form.error = None;
                }
            });
            ui.add_space(4.0);

            match state.launch_form.mode {
                LaunchMode::Place => {
                    ui.label(
                        RichText::new("Place ID")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 24.0],
                        TextEdit::singleline(&mut state.launch_form.place_id_input)
                            .hint_text("e.g. 2753915549"),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Job ID (optional server instance UUID)")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 24.0],
                        TextEdit::singleline(&mut state.launch_form.job_id_input)
                            .hint_text("Leave blank to join any public server"),
                    );
                }
                LaunchMode::PrivateServerLink => {
                    ui.label(
                        RichText::new("Roblox private/VIP server link (HTTPS, masked)")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 24.0],
                        TextEdit::singleline(&mut state.launch_form.private_link_input)
                            .password(true)
                            .hint_text("https://www.roblox.com/games/<place>?privateServerLinkCode=..."),
                    );
                    ui.label(
                        RichText::new(
                            "Validated locally against official roblox.com hosts; link code is zeroized on launch.",
                        )
                        .color(palette.text_muted)
                        .small(),
                    );
                }
            }

            if let Some(err) = &state.launch_form.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).color(palette.status_error).small());
            }

            if !state.launch_form.outcomes.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new("Launch Results")
                        .strong()
                        .color(palette.text_primary)
                        .small(),
                );
                ScrollArea::vertical().max_height(130.0).show(ui, |ui| {
                    for outcome in &state.launch_form.outcomes {
                        ui.horizontal(|ui| match &outcome.result {
                            Ok(()) => {
                                ui.label(
                                    RichText::new(format!("✓ @{} launched", outcome.username))
                                        .color(palette.status_online)
                                        .small(),
                                );
                            }
                            Err(err) => {
                                ui.label(
                                    RichText::new(format!("✗ @{}: {err}", outcome.username))
                                        .color(palette.status_error)
                                        .small(),
                                );
                            }
                        });
                    }
                });
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = if state.launch_form.targets.len() == 1 {
                    "Launch"
                } else {
                    "Launch All"
                };
                let launch_btn = Button::new(RichText::new(label).color(palette.on_accent()))
                    .fill(palette.accent);
                if ui
                    .add_enabled(!state.launch_form.submitting, launch_btn)
                    .clicked()
                {
                    match state.launch_form.build_target() {
                        Ok(target) => {
                            let accounts = state.launch_form.targets.clone();
                            state.launch_form.clear_sensitive();
                            state.launch_form.error = None;
                            state.launch_form.outcomes.clear();
                            state.launch_form.submitting = true;
                            commands.push(WorkerCommand::LaunchAccounts { accounts, target });
                        }
                        Err(msg) => {
                            state.launch_form.error = Some(msg);
                        }
                    }
                }
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
                if state.launch_form.submitting {
                    ui.spinner();
                    ui.label(
                        RichText::new("Fetching auth ticket(s)...")
                            .color(palette.text_secondary)
                            .small(),
                    );
                }
            });
        });

    if !open || close_clicked {
        state.launch_form.close_and_clear();
        state.active_modal = ActiveModal::None;
    }

    commands
}
