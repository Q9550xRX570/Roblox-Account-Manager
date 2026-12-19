//! Single & bulk `.ROBLOSECURITY` cookie import modal.
//!
//! Security invariants:
//! - Cookie input fields are strictly masked (`TextEdit::password(true)`).
//! - Input buffers are zeroized immediately on submit, cancel, or modal close.
//! - Per-item results never echo raw cookie text — only item/line indices and usernames/errors.

use egui::{Button, RichText, ScrollArea, TextEdit, Ui, Window};

use crate::state::{ActiveModal, AppState, ImportMode, parse_tags};
use crate::theme::ThemePalette;
use crate::worker::WorkerCommand;

/// Render the import modal if currently open.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> Vec<WorkerCommand> {
    if !matches!(state.active_modal, ActiveModal::Import) {
        return Vec::new();
    }

    let groups = state
        .payload
        .as_ref()
        .map(|p| p.groups.clone())
        .unwrap_or_default();

    let mut open = true;
    let mut close_clicked = false;
    let mut commands = Vec::new();

    Window::new("Import Account Cookies")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(480.0);

            ui.horizontal(|ui| {
                if ui
                    .selectable_label(state.import_form.mode == ImportMode::Single, "Single")
                    .clicked()
                    && !state.import_form.submitting
                {
                    state.import_form.mode = ImportMode::Single;
                    state.import_form.error = None;
                }
                if ui
                    .selectable_label(state.import_form.mode == ImportMode::Bulk, "Bulk")
                    .clicked()
                    && !state.import_form.submitting
                {
                    state.import_form.mode = ImportMode::Bulk;
                    state.import_form.error = None;
                }
            });
            ui.separator();

            match state.import_form.mode {
                ImportMode::Single => {
                    ui.label(
                        RichText::new(".ROBLOSECURITY cookie (masked; cleared immediately on submit)")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 26.0],
                        TextEdit::singleline(&mut state.import_form.single_cookie)
                            .password(true)
                            .hint_text("Paste .ROBLOSECURITY cookie"),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Optional alias")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 24.0],
                        TextEdit::singleline(&mut state.import_form.single_alias)
                            .hint_text("e.g. Main Account"),
                    );
                }
                ImportMode::Bulk => {
                    let count = state.import_form.bulk_candidate_count();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("One .ROBLOSECURITY cookie per line (masked)")
                                .color(palette.text_secondary)
                                .small(),
                        );
                        ui.label(
                            RichText::new(format!("({count} detected)"))
                                .color(palette.accent)
                                .small(),
                        );
                    });
                    ui.add_sized(
                        [ui.available_width(), 120.0],
                        TextEdit::multiline(&mut state.import_form.bulk_cookies)
                            .password(true)
                            .hint_text("Paste one cookie per line (# comments ignored)"),
                    );
                }
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Group:").color(palette.text_secondary).small());
                let selected_name = state
                    .import_form
                    .group_id
                    .as_deref()
                    .and_then(|gid| groups.iter().find(|g| g.id == gid))
                    .map_or("Ungrouped", |g| g.name.as_str());
                egui::ComboBox::from_id_salt("import_group_combo")
                    .width(150.0)
                    .selected_text(selected_name)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.import_form.group_id, None, "Ungrouped");
                        for g in &groups {
                            ui.selectable_value(
                                &mut state.import_form.group_id,
                                Some(g.id.clone()),
                                &g.name,
                            );
                        }
                    });
            });

            ui.add_space(4.0);
            ui.label(
                RichText::new("Tags (comma-separated)")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut state.import_form.tags_input)
                    .hint_text("e.g. main, verified"),
            );

            ui.label(
                RichText::new(
                    "Cookies are validated against Roblox over TLS (rustls) and encrypted into your vault immediately. Raw cookies are never logged.",
                )
                .color(palette.text_muted)
                .small(),
            );

            if let Some(err) = &state.import_form.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).color(palette.status_error).small());
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Validate & Import").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui
                    .add_enabled(!state.import_form.submitting, btn)
                    .clicked()
                {
                    let cookies = state.import_form.collect_cookies();
                    if cookies.is_empty() {
                        state.import_form.error =
                            Some("Enter at least one non-empty cookie.".to_owned());
                    } else {
                        let tags = parse_tags(&state.import_form.tags_input);
                        let group_id = state.import_form.group_id.clone();
                        let single_alias = (state.import_form.mode == ImportMode::Single)
                            .then(|| state.import_form.single_alias.trim().to_owned())
                            .filter(|s| !s.is_empty());

                        // Security: zeroize and clear raw cookie buffers immediately upon submit.
                        state.import_form.clear_secrets();
                        state.import_form.single_alias.clear();
                        state.import_form.error = None;
                        state.import_form.outcomes.clear();
                        state.import_form.submitting = true;

                        commands.push(WorkerCommand::ValidateAndImportCookies {
                            cookies,
                            group_id,
                            tags,
                            single_alias,
                        });
                    }
                }
                if state.import_form.submitting {
                    ui.spinner();
                    ui.label(RichText::new("Validating...").color(palette.text_secondary).small());
                }
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
            });

            if !state.import_form.outcomes.is_empty() {
                ui.add_space(8.0);
                ui.separator();
                ui.label(
                    RichText::new("Import Results")
                        .strong()
                        .color(palette.text_primary)
                        .small(),
                );
                ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    for outcome in &state.import_form.outcomes {
                        match &outcome.result {
                            Ok(summary) => {
                                let verb = if summary.updated_existing {
                                    "Updated"
                                } else {
                                    "Added"
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "Item #{}: {verb} @{} (ID {})",
                                        outcome.index, summary.username, summary.user_id
                                    ))
                                    .color(palette.status_online)
                                    .small(),
                                );
                            }
                            Err(err) => {
                                ui.label(
                                    RichText::new(format!("Item #{}: {err}", outcome.index))
                                        .color(palette.status_error)
                                        .small(),
                                );
                            }
                        }
                    }
                });
            }
        });

    if !open || close_clicked {
        state.import_form.reset_and_clear();
        state.active_modal = ActiveModal::None;
    }

    commands
}
