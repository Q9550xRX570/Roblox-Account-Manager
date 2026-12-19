//! Browser-first Add Account modal with optional masked `.ROBLOSECURITY` import.
//!
//! Security invariants:
//! - Never reads, scrapes, or extracts cookies from external browsers.
//! - Opens the official `https://www.roblox.com/login` page in the user's default browser.
//! - Cookie input fields are strictly masked (`TextEdit::password(true)`) and zeroized on submit.

use egui::{
    Button, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, TextEdit, Ui, Window,
};

use crate::platform::now_unix_secs;
use crate::state::{ActiveModal, AppState, ImportMode, NoticeKind, StatusNotice, parse_tags};
use crate::theme::{ROUNDING_CONTROL, ThemePalette};
use crate::worker::WorkerCommand;

/// Render the Add Account modal if currently open.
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

    Window::new("Add Account")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(460.0);

            // Step 1: Browser-first sign-in card
            let browser_card = Frame::new()
                .fill(palette.bg_elevated)
                .stroke(Stroke::new(1.0, palette.border_subtle))
                .corner_radius(CornerRadius::same(ROUNDING_CONTROL))
                .inner_margin(Margin::same(10));
            browser_card.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Sign in with your browser")
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(3.0);
                ui.label(
                    RichText::new(
                        "Roblox Account Manager never pulls cookies from your browser automatically. Sign in safely on the official Roblox website in your default browser:",
                    )
                    .color(palette.text_secondary)
                    .small(),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (kind, label) in [
                        (crate::platform::BrowserKind::Chrome, "Isolated Chrome"),
                        (crate::platform::BrowserKind::Firefox, "Isolated Firefox"),
                        (crate::platform::BrowserKind::Default, "Default Browser"),
                    ] {
                        if ui.button(label).clicked() {
                            match crate::platform::open_browser_login(kind, &state.data_dir) {
                                Ok(msg) => {
                                    state.notice = Some(StatusNotice::info(msg.clone()));
                                    state.log_activity(NoticeKind::Info, msg, now_unix_secs());
                                }
                                Err(err) => {
                                    state.import_form.error = Some(err);
                                }
                            }
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Isolated Chrome / Firefox opens a brand-new separate profile under app data. It never touches, reads, or deletes your main browser accounts (bypasses Roblox's 5-account limit).",
                    )
                    .color(palette.text_muted)
                    .small(),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Optional: To save the account here for one-click launching, copy its .ROBLOSECURITY cookie from DevTools (F12 → Application → Cookies → roblox.com) and paste it below.",
                    )
                    .color(palette.text_muted)
                    .small(),
                );
            });

            ui.add_space(8.0);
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
                        RichText::new(".ROBLOSECURITY (hidden and wiped from memory after adding)")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 28.0],
                        TextEdit::singleline(&mut state.import_form.single_cookie)
                            .password(true)
                            .hint_text("Paste .ROBLOSECURITY here"),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Label / Alias (optional)")
                            .color(palette.text_secondary)
                            .small(),
                    );
                    ui.add_sized(
                        [ui.available_width(), 26.0],
                        TextEdit::singleline(&mut state.import_form.single_alias)
                            .hint_text("e.g. Main, Alt"),
                    );
                }
                ImportMode::Bulk => {
                    let count = state.import_form.bulk_candidate_count();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("One cookie per line (hidden)")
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
                        [ui.available_width(), 110.0],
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
                RichText::new("Tags (optional, comma-separated)")
                    .color(palette.text_secondary)
                    .small(),
            );
            ui.add_sized(
                [ui.available_width(), 24.0],
                TextEdit::singleline(&mut state.import_form.tags_input)
                    .hint_text("e.g. main, verified"),
            );

            if let Some(err) = &state.import_form.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).color(palette.status_error).small());
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let btn = Button::new(RichText::new("Add Account").color(palette.on_accent()))
                    .fill(palette.accent);
                if ui
                    .add_enabled(!state.import_form.submitting, btn)
                    .clicked()
                {
                    let cookies = state.import_form.collect_cookies();
                    if cookies.is_empty() {
                        state.import_form.error =
                            Some("Paste a cookie above, or sign in directly in your browser.".to_owned());
                    } else {
                        let tags = parse_tags(&state.import_form.tags_input);
                        let group_id = state.import_form.group_id.clone();
                        let single_alias = (state.import_form.mode == ImportMode::Single)
                            .then(|| state.import_form.single_alias.trim().to_owned())
                            .filter(|s| !s.is_empty());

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
                    ui.label(
                        RichText::new("Checking account...")
                            .color(palette.text_secondary)
                            .small(),
                    );
                }
                if ui.button("Close").clicked() {
                    close_clicked = true;
                }
            });

            if !state.import_form.outcomes.is_empty() {
                ui.add_space(8.0);
                ui.separator();
                ui.label(
                    RichText::new("Results")
                        .strong()
                        .color(palette.text_primary)
                        .small(),
                );
                ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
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
                                        "#{}: {verb} @{} (ID {})",
                                        outcome.index, summary.username, summary.user_id
                                    ))
                                    .color(palette.status_online)
                                    .small(),
                                );
                            }
                            Err(err) => {
                                ui.label(
                                    RichText::new(format!("#{}: {err}", outcome.index))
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
