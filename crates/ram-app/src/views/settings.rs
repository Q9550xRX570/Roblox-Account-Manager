//! 2-column Settings view (`120px` sub-nav + scrollable right panel) with full 19-token
//! Theme Editor, WCAG contrast readout, isolated browser selector, plain-language encryption
//! controls, backups, and destructive Wipe All Data action.

use std::path::PathBuf;
use std::time::Instant;

use egui::{
    Align2, Button, Color32, CornerRadius, DragValue, Frame, Margin, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, Ui, Vec2, Window,
};
use ram_core::{ProtectorMode, SecretString};
use zeroize::Zeroize;

use crate::icons::{self, Icon};
use crate::platform::reveal_data_folder;
use crate::state::{
    ALL_TILE_LAYOUTS, ActiveModal, AppState, StatusNotice, ThemeDialogMode, VaultStage,
    protector_mode_label, protector_mode_summary, tile_layout_label, validate_new_password,
};
use crate::theme::{
    BUILTIN_PRESETS, ColorRole, FONT_BODY, FONT_MICRO, FONT_SUB, ROUNDING_BADGE, ROUNDING_CONTROL,
    SETTINGS_SUBNAV_WIDTH, ThemeDefinition, ThemePalette, color_to_hex, ease_out_cubic,
    is_builtin_preset_name, parse_hex_color,
};
use crate::ui_prefs::{PreferredBrowser, SettingsSubTab};
use crate::worker::WorkerCommand;

/// Actions returned from the settings view.
#[derive(Debug, Default)]
pub struct SettingsActions {
    pub commands: Vec<WorkerCommand>,
    pub save_requested: bool,
    pub prefs_save_requested: bool,
    pub copy_text: Option<String>,
    pub open_tiling_tab: bool,
    pub theme_changed: bool,
    pub always_on_top_changed: Option<bool>,
}

/// Render the 2-column Settings view.
pub fn show(ui: &mut Ui, state: &mut AppState, palette: &ThemePalette) -> SettingsActions {
    let mut actions = SettingsActions::default();

    let total_w = ui.available_width();
    let total_h = ui.available_height();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Left 120px sub-navigation column (`BG` bg, `1px solid LINE` right border)
        let nav_frame = Frame::new()
            .fill(palette.bg)
            .inner_margin(Margin::symmetric(8, 10));
        let (nav_rect, _) =
            ui.allocate_exact_size(egui::vec2(SETTINGS_SUBNAV_WIDTH, total_h), Sense::hover());
        ui.painter().rect_filled(nav_rect, 0, palette.bg);
        ui.painter().line_segment(
            [nav_rect.right_top(), nav_rect.right_bottom()],
            Stroke::new(1.0, palette.line),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(nav_rect), |ui| {
            nav_frame.show(ui, |ui| {
                ui.label(
                    RichText::new("Settings")
                        .size(FONT_MICRO)
                        .strong()
                        .color(palette.muted),
                );
                ui.add_space(6.0);
                for tab in SettingsSubTab::ALL {
                    let active = state.settings_sub_tab == tab;
                    let (bg, border, fg) = if active {
                        (palette.raised, palette.hover, palette.text)
                    } else {
                        (Color32::TRANSPARENT, Color32::TRANSPARENT, palette.muted)
                    };
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 26.0),
                        Sense::click(),
                    );
                    let draw_bg = if active {
                        bg
                    } else if resp.hovered() {
                        palette.input
                    } else {
                        bg
                    };
                    if draw_bg.a() > 0 {
                        ui.painter().rect_filled(rect, ROUNDING_CONTROL, draw_bg);
                    }
                    if border.a() > 0 {
                        ui.painter().rect_stroke(
                            rect,
                            ROUNDING_CONTROL,
                            Stroke::new(1.0, border),
                            StrokeKind::Inside,
                        );
                    }
                    let text_c = if active || resp.hovered() {
                        palette.text
                    } else {
                        fg
                    };
                    ui.painter().text(
                        egui::pos2(rect.left() + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        tab.label(),
                        egui::FontId::proportional(FONT_BODY),
                        text_c,
                    );
                    if resp.clicked() && state.settings_sub_tab != tab {
                        state.settings_sub_tab = tab;
                        state.last_settings_tab_switch_at = Instant::now();
                    }
                    ui.add_space(2.0);
                }
            });
        });

        // Right scrollable content stack (`16px 14px` margin, `6px` spacing)
        let content_w = (total_w - SETTINGS_SUBNAV_WIDTH).max(200.0);
        let (content_rect, _) =
            ui.allocate_exact_size(egui::vec2(content_w, total_h), Sense::hover());

        // 150ms OutCubic fade-in on Settings sub-tab switch
        let fade = if state.ui_prefs.smooth_animations {
            let elapsed = state.last_settings_tab_switch_at.elapsed().as_secs_f32() / 0.15;
            if elapsed < 1.0 {
                ui.ctx().request_repaint();
            }
            ease_out_cubic(elapsed)
        } else {
            1.0
        };

        ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
            ui.set_opacity(fade);
            Frame::new()
                .fill(palette.bg)
                .inner_margin(Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("settings_content_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            match state.settings_sub_tab {
                                SettingsSubTab::General => {
                                    show_general(ui, state, palette, &mut actions);
                                }
                                SettingsSubTab::Roblox => {
                                    show_roblox(ui, state, palette, &mut actions);
                                }
                                SettingsSubTab::Themes => {
                                    show_themes(ui, state, palette, &mut actions);
                                }
                                SettingsSubTab::Misc => {
                                    show_misc(ui, state, palette, &mut actions);
                                }
                                SettingsSubTab::About => {
                                    show_about(ui, palette);
                                }
                            }
                        });
                });
        });
    });

    show_theme_dialog(ui, state, palette, &mut actions);
    actions
}

fn show_general(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut SettingsActions,
) {
    icons::section_kicker(ui, "WINDOW", palette);
    if icons::sharp_checkbox(
        ui,
        &mut state.ui_prefs.always_on_top,
        "Always on Top",
        palette,
        false,
        FONT_BODY,
    )
    .changed()
    {
        actions.prefs_save_requested = true;
        actions.always_on_top_changed = Some(state.ui_prefs.always_on_top);
    }
    if icons::sharp_checkbox(
        ui,
        &mut state.ui_prefs.smooth_animations,
        "Smooth Animations (hover tints & tab fades)",
        palette,
        false,
        FONT_BODY,
    )
    .changed()
    {
        actions.prefs_save_requested = true;
    }
    if icons::sharp_checkbox(
        ui,
        &mut state.ui_prefs.show_loading_screen,
        "Show Loading Screen on Startup",
        palette,
        false,
        FONT_BODY,
    )
    .changed()
    {
        actions.prefs_save_requested = true;
    }

    ui.add_space(10.0);
    icons::section_kicker(ui, "LAUNCH", palette);
    if icons::sharp_checkbox(
        ui,
        &mut state.ui_prefs.confirm_before_launch,
        "Confirm Before Launch",
        palette,
        false,
        FONT_BODY,
    )
    .changed()
    {
        actions.prefs_save_requested = true;
    }

    ui.add_space(10.0);
    icons::section_kicker(ui, "ACCOUNTS LIST", palette);
    if let Some(payload) = &mut state.payload {
        ui.horizontal(|ui| {
            ui.add_sized(
                [180.0, 22.0],
                egui::Label::new(
                    RichText::new("Auto-lock after idle (0 = off):")
                        .size(FONT_BODY)
                        .color(palette.muted),
                ),
            );
            if ui
                .add_sized(
                    [72.0, 24.0],
                    DragValue::new(&mut payload.settings.auto_lock_minutes)
                        .range(0..=1440)
                        .suffix(" min"),
                )
                .changed()
            {
                state.dirty = true;
                actions.save_requested = true;
            }
        });
        ui.horizontal(|ui| {
            ui.add_sized(
                [180.0, 22.0],
                egui::Label::new(
                    RichText::new("Presence refresh (0 = manual):")
                        .size(FONT_BODY)
                        .color(palette.muted),
                ),
            );
            if ui
                .add_sized(
                    [72.0, 24.0],
                    DragValue::new(&mut payload.settings.presence_poll_seconds)
                        .range(0..=3600)
                        .suffix(" s"),
                )
                .changed()
            {
                state.dirty = true;
                actions.save_requested = true;
                state
                    .presence
                    .schedule_next_poll(Instant::now(), payload.settings.presence_poll_seconds);
            }
        });
    }

    ui.add_space(10.0);
    icons::section_kicker(ui, "RECENT GAMES", palette);
    ui.horizontal(|ui| {
        ui.add_sized(
            [180.0, 22.0],
            egui::Label::new(
                RichText::new("Max Recent Games:")
                    .size(FONT_BODY)
                    .color(palette.muted),
            ),
        );
        if ui
            .add_sized(
                [72.0, 24.0],
                DragValue::new(&mut state.ui_prefs.max_recent_games).range(5..=50),
            )
            .changed()
        {
            actions.prefs_save_requested = true;
        }
    });
}

fn show_roblox(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut SettingsActions,
) {
    icons::section_kicker(ui, "WINDOW GRID / TILING", palette);
    ui.label(
        RichText::new("Arrange open Roblox windows safely using allowlisted Win32 APIs (EnumWindows & SetWindowPos only).")
            .size(FONT_SUB)
            .color(palette.muted),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for layout in ALL_TILE_LAYOUTS {
            if icons::sharp_radio(
                ui,
                state.tiling.layout == layout,
                tile_layout_label(layout),
                palette,
            )
            .clicked()
            {
                state.tiling.layout = layout;
                if let Some(payload) = &mut state.payload {
                    payload.settings.default_tile_layout = layout;
                    state.dirty = true;
                    actions.save_requested = true;
                }
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Window gap:")
                .size(FONT_BODY)
                .color(palette.muted),
        );
        if ui
            .add_sized(
                [72.0, 24.0],
                DragValue::new(&mut state.tiling.gap_px)
                    .range(0..=64)
                    .suffix(" px"),
            )
            .changed()
            && let Some(payload) = &mut state.payload
        {
            payload.settings.tile_gap_px = state.tiling.gap_px;
            state.dirty = true;
            actions.save_requested = true;
        }
    });
    ui.add_space(4.0);
    if icons::matte_button(
        ui,
        egui::vec2(170.0, 26.0),
        palette.input,
        palette.select,
        palette.line,
        palette.hover,
        Some(Icon::Grid),
        palette.muted,
        "Open Window Tiling",
        palette.text,
        FONT_BODY,
        false,
        true,
        ROUNDING_CONTROL,
    )
    .clicked()
    {
        actions.open_tiling_tab = true;
    }

    ui.add_space(12.0);
    icons::section_kicker(ui, "SECURITY BOUNDARIES", palette);
    ui.label(
        RichText::new(
            "Launch uses the official roblox-player: / roblox:// protocol via ShellExecuteW. \
             Custom bootstrapper hooking, DLL/memory injection, Handle64 handle closing, and RAM boosting are intentionally excluded.",
        )
        .size(FONT_SUB)
        .color(palette.muted),
    );
}

fn show_themes(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut SettingsActions,
) {
    // 1. THEME LIBRARY
    icons::section_kicker(ui, "THEME LIBRARY", palette);
    let all_names = state.ui_prefs.theme_library.all_names();
    let active_name = state.ui_prefs.theme_library.active_theme_name.clone();
    let is_builtin = is_builtin_preset_name(&active_name);

    let mut chosen_theme: Option<String> = None;
    egui::ComboBox::from_id_salt("theme_library_selector")
        .width(ui.available_width().min(280.0))
        .selected_text(&active_name)
        .show_ui(ui, |ui| {
            for name in &all_names {
                let tag = if is_builtin_preset_name(name) {
                    name.clone()
                } else {
                    format!("{name} (Custom)")
                };
                if ui
                    .selectable_label(name.eq_ignore_ascii_case(&active_name), tag)
                    .clicked()
                {
                    chosen_theme = Some(name.clone());
                }
            }
        });
    if let Some(name) = chosen_theme {
        let def = state.ui_prefs.theme_library.get(&name);
        state.ui_prefs.theme_library.active_theme_name = def.name.clone();
        state.theme_editor.load(def);
        actions.prefs_save_requested = true;
        actions.theme_changed = true;
    }

    // 5-button row: New, Rename, Delete, Import, Export
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let btn_w = 58.0;
        if ui
            .add_sized(
                [btn_w, 26.0],
                Button::new(RichText::new("New").size(FONT_BODY)),
            )
            .clicked()
        {
            state.theme_editor.dialog = ThemeDialogMode::New {
                name: format!("{} Copy", active_name),
            };
        }
        if ui
            .add_enabled(
                !is_builtin,
                Button::new(RichText::new("Rename").size(FONT_BODY))
                    .min_size(egui::vec2(btn_w, 26.0)),
            )
            .clicked()
        {
            state.theme_editor.dialog = ThemeDialogMode::Rename {
                name: active_name.clone(),
            };
        }
        if ui
            .add_enabled(
                !is_builtin,
                Button::new(RichText::new("Delete").size(FONT_BODY))
                    .min_size(egui::vec2(btn_w, 26.0)),
            )
            .clicked()
        {
            match state.ui_prefs.theme_library.delete_custom(&active_name) {
                Ok(()) => {
                    let def = state.ui_prefs.active_theme_def();
                    state.theme_editor.load(def);
                    state.theme_editor.notice = Some(StatusNotice::info("Deleted custom theme."));
                    actions.prefs_save_requested = true;
                    actions.theme_changed = true;
                }
                Err(e) => {
                    state.theme_editor.notice = Some(StatusNotice::error(e));
                }
            }
        }
        if ui
            .add_sized(
                [btn_w, 26.0],
                Button::new(RichText::new("Import").size(FONT_BODY)),
            )
            .clicked()
        {
            state.theme_editor.dialog = ThemeDialogMode::ImportJson {
                json: String::new(),
            };
        }
        if ui
            .add_sized(
                [btn_w, 26.0],
                Button::new(RichText::new("Export").size(FONT_BODY)),
            )
            .clicked()
        {
            let json = serde_json::to_string_pretty(&state.theme_editor.draft).unwrap_or_default();
            state.theme_editor.dialog = ThemeDialogMode::ExportJson { json };
        }
    });

    // Save row: status + Revert changes + Save theme
    ui.horizontal(|ui| {
        let status_text = if state.theme_editor.dirty {
            "Unsaved changes"
        } else {
            "Saved"
        };
        let status_color = if state.theme_editor.dirty {
            palette.status_warning
        } else {
            palette.muted
        };
        ui.label(
            RichText::new(status_text)
                .size(FONT_SUB)
                .color(status_color),
        );

        if ui
            .add_enabled(
                state.theme_editor.dirty,
                Button::new(RichText::new("Revert changes").size(FONT_BODY))
                    .min_size(egui::vec2(96.0, 26.0)),
            )
            .clicked()
        {
            let def = state.ui_prefs.theme_library.get(&active_name);
            state.theme_editor.load(def);
            actions.theme_changed = true;
        }

        let save_btn = Button::new(
            RichText::new("Save theme")
                .strong()
                .size(FONT_BODY)
                .color(palette.text),
        )
        .fill(if state.theme_editor.dirty {
            palette.select
        } else {
            palette.input
        })
        .stroke(Stroke::new(
            1.0,
            if state.theme_editor.dirty {
                palette.accent
            } else {
                palette.line
            },
        ))
        .min_size(egui::vec2(88.0, 26.0));
        if ui.add(save_btn).clicked() {
            if is_builtin_preset_name(&state.theme_editor.draft.name) {
                state.theme_editor.dialog = ThemeDialogMode::New {
                    name: format!("{} Custom", state.theme_editor.draft.name),
                };
                state.theme_editor.notice = Some(StatusNotice::info(
                    "Built-in presets are read-only. Name your custom copy to save.",
                ));
            } else {
                let def = state.theme_editor.draft.clone();
                match state.ui_prefs.theme_library.upsert_custom(def.clone()) {
                    Ok(()) => {
                        state.ui_prefs.theme_library.active_theme_name = def.name;
                        state.theme_editor.dirty = false;
                        state.theme_editor.notice = Some(StatusNotice::success("Theme saved."));
                        actions.prefs_save_requested = true;
                        actions.theme_changed = true;
                    }
                    Err(e) => {
                        state.theme_editor.notice = Some(StatusNotice::error(e));
                    }
                }
            }
        }
    });

    if let Some(notice) = &state.theme_editor.notice {
        ui.label(
            RichText::new(&notice.message)
                .size(FONT_SUB)
                .color(palette.notice_color(notice.kind)),
        );
    }

    ui.add_space(10.0);
    // 2. PREVIEW swatch grid (1-6 cols based on width / 80, 36px row height)
    icons::section_kicker(ui, "PREVIEW", palette);
    let avail_w = ui.available_width();
    let cols = ((avail_w / 80.0).floor() as usize).clamp(1, 6);
    let cell_w = ((avail_w - (cols.saturating_sub(1) as f32) * 6.0) / cols as f32).max(60.0);
    let preview_palette = ThemePalette::from_definition(&state.theme_editor.draft, palette.theme);

    for chunk in ColorRole::ALL.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for role in chunk {
                let c = preview_palette.role_color(*role);
                let text_on_swatch = if crate::theme::contrast_ratio(c, Color32::WHITE)
                    >= crate::theme::contrast_ratio(c, Color32::from_rgb(0x10, 0x10, 0x10))
                {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(0x10, 0x10, 0x10)
                };
                let (rect, _) = ui.allocate_exact_size(egui::vec2(cell_w, 36.0), Sense::hover());
                ui.painter().text(
                    egui::pos2(rect.left(), rect.top() + 2.0),
                    Align2::LEFT_TOP,
                    role.label(),
                    egui::FontId::proportional(FONT_MICRO),
                    palette.muted,
                );
                let pill_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left(), rect.top() + 14.0),
                    egui::vec2(rect.width(), 18.0),
                );
                ui.painter()
                    .rect_filled(pill_rect, CornerRadius::same(ROUNDING_BADGE), c);
                ui.painter().rect_stroke(
                    pill_rect,
                    CornerRadius::same(ROUNDING_BADGE),
                    Stroke::new(1.0, palette.line),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    pill_rect.center(),
                    Align2::CENTER_CENTER,
                    "Text",
                    egui::FontId::proportional(FONT_BODY),
                    text_on_swatch,
                );
            }
        });
    }

    ui.add_space(10.0);
    // 3. BACKGROUND (Translucent surface mode toggle — menus/popups stay 100% opaque)
    icons::section_kicker(ui, "BACKGROUND", palette);
    if icons::sharp_checkbox(
        ui,
        &mut state.theme_editor.draft.translucent_surfaces,
        "Translucent surface mode (keeps menus & popups 100% opaque)",
        palette,
        false,
        FONT_BODY,
    )
    .changed()
    {
        state.theme_editor.dirty = true;
        actions.theme_changed = true;
    }

    ui.add_space(10.0);
    // 4. COLORS editor + WCAG contrast readout
    let contrast = preview_palette.text_surface_contrast();
    let contrast_color = if contrast >= 4.5 {
        palette.status_online
    } else {
        palette.status_warning
    };
    ui.horizontal(|ui| {
        icons::section_kicker(ui, "COLORS", palette);
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!("Text on surface: {contrast:.1}:1"))
                .size(FONT_SUB)
                .color(contrast_color),
        );
    });

    let color_cols = if avail_w >= 600.0 { 2 } else { 1 };
    render_color_role_grid(ui, state, palette, &ColorRole::BASE, color_cols, actions);

    ui.add_space(6.0);
    icons::sharp_checkbox(
        ui,
        &mut state.theme_editor.show_advanced,
        "Advanced interaction colors",
        palette,
        false,
        FONT_BODY,
    );
    if state.theme_editor.show_advanced {
        ui.add_space(4.0);
        render_color_role_grid(ui, state, palette, &ColorRole::DERIVED, color_cols, actions);
    }

    ui.add_space(10.0);
    // Built-in quick preset strip
    icons::section_kicker(ui, "BUILT-IN PRESETS", palette);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for preset in BUILTIN_PRESETS {
            let active = active_name.eq_ignore_ascii_case(preset.name);
            let accent = parse_hex_color(preset.accent).unwrap_or(palette.accent);
            let btn = Button::new(RichText::new(preset.name).size(FONT_SUB).color(if active {
                palette.text
            } else {
                palette.muted
            }))
            .fill(if active {
                palette.raised
            } else {
                palette.input
            })
            .stroke(Stroke::new(1.0, if active { accent } else { palette.line }))
            .corner_radius(CornerRadius::same(ROUNDING_BADGE));
            if ui.add(btn).clicked() {
                let def = preset.to_definition();
                state.ui_prefs.theme_library.active_theme_name = def.name.clone();
                state.theme_editor.load(def);
                actions.prefs_save_requested = true;
                actions.theme_changed = true;
            }
        }
    });
}

fn render_color_role_grid(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    roles: &[ColorRole],
    cols: usize,
    actions: &mut SettingsActions,
) {
    let avail_w = ui.available_width();
    let cell_w = ((avail_w - (cols.saturating_sub(1) as f32) * 10.0) / cols as f32).max(200.0);

    for chunk in roles.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for &role in chunk {
                let idx = ColorRole::ALL.iter().position(|r| *r == role).unwrap_or(0);
                let resolved =
                    ThemePalette::from_definition(&state.theme_editor.draft, palette.theme);
                let mut color = resolved.role_color(role);

                ui.allocate_ui(egui::vec2(cell_w, 26.0), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        // 14x14 color square picker
                        if ui.color_edit_button_srgba(&mut color).changed() {
                            let hex = color_to_hex(color);
                            state.theme_editor.set_role_hex(role, hex);
                            actions.theme_changed = true;
                        }
                        ui.add_sized(
                            [104.0, 22.0],
                            egui::Label::new(
                                RichText::new(role.label())
                                    .size(FONT_SUB)
                                    .color(palette.text),
                            ),
                        );
                        let resp = ui.add_sized(
                            [70.0, 22.0],
                            TextEdit::singleline(&mut state.theme_editor.hex_inputs[idx])
                                .font(egui::FontId::monospace(FONT_SUB)),
                        );
                        if resp.changed() {
                            let val = state.theme_editor.hex_inputs[idx].clone();
                            state.theme_editor.set_role_hex(role, val);
                            actions.theme_changed = true;
                        }
                        if ui
                            .add_sized(
                                [46.0, 22.0],
                                Button::new(RichText::new("Reset").size(FONT_SUB)),
                            )
                            .clicked()
                        {
                            state.theme_editor.reset_role(role);
                            actions.theme_changed = true;
                        }
                    });
                });
            }
        });
    }
}

fn show_theme_dialog(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut SettingsActions,
) {
    if matches!(state.theme_editor.dialog, ThemeDialogMode::None) {
        return;
    }

    let mut open = true;
    let mut close = false;
    let mut submit_new: Option<String> = None;
    let mut submit_rename: Option<String> = None;
    let mut submit_import: Option<String> = None;

    let title = match &state.theme_editor.dialog {
        ThemeDialogMode::New { .. } => "New Custom Theme",
        ThemeDialogMode::Rename { .. } => "Rename Theme",
        ThemeDialogMode::ImportJson { .. } => "Import Theme JSON",
        ThemeDialogMode::ExportJson { .. } => "Export Theme JSON",
        ThemeDialogMode::None => "",
    };

    Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ui.ctx(), |ui| {
            ui.set_width(360.0);
            match &mut state.theme_editor.dialog {
                ThemeDialogMode::New { name } => {
                    ui.label(
                        RichText::new("Theme name:")
                            .size(FONT_BODY)
                            .color(palette.muted),
                    );
                    ui.add_sized([ui.available_width(), 24.0], TextEdit::singleline(name));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Create").clicked() {
                            submit_new = Some(name.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                ThemeDialogMode::Rename { name } => {
                    ui.label(
                        RichText::new("New name:")
                            .size(FONT_BODY)
                            .color(palette.muted),
                    );
                    ui.add_sized([ui.available_width(), 24.0], TextEdit::singleline(name));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Rename").clicked() {
                            submit_rename = Some(name.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                ThemeDialogMode::ImportJson { json } => {
                    ui.label(
                        RichText::new("Paste theme JSON:")
                            .size(FONT_BODY)
                            .color(palette.muted),
                    );
                    ui.add_sized(
                        [ui.available_width(), 160.0],
                        TextEdit::multiline(json).font(egui::FontId::monospace(FONT_SUB)),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Import").clicked() {
                            submit_import = Some(json.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                }
                ThemeDialogMode::ExportJson { json } => {
                    ui.add_sized(
                        [ui.available_width(), 180.0],
                        TextEdit::multiline(json).font(egui::FontId::monospace(FONT_SUB)),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Copy JSON").clicked() {
                            actions.copy_text = Some(json.clone());
                            state.theme_editor.notice =
                                Some(StatusNotice::info("Copied theme JSON to clipboard."));
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                }
                ThemeDialogMode::None => {}
            }
        });

    if let Some(new_name) = submit_new {
        let mut def = state.theme_editor.draft.clone();
        def.name = new_name.trim().to_owned();
        match state.ui_prefs.theme_library.upsert_custom(def.clone()) {
            Ok(()) => {
                state.ui_prefs.theme_library.active_theme_name = def.name.clone();
                state.theme_editor.load(def);
                state.theme_editor.notice = Some(StatusNotice::success("Created custom theme."));
                actions.prefs_save_requested = true;
                actions.theme_changed = true;
                close = true;
            }
            Err(e) => state.theme_editor.notice = Some(StatusNotice::error(e)),
        }
    }
    if let Some(new_name) = submit_rename {
        let old = state.ui_prefs.theme_library.active_theme_name.clone();
        match state.ui_prefs.theme_library.rename_custom(&old, &new_name) {
            Ok(()) => {
                let def = state.ui_prefs.active_theme_def();
                state.theme_editor.load(def);
                state.theme_editor.notice = Some(StatusNotice::success("Renamed theme."));
                actions.prefs_save_requested = true;
                close = true;
            }
            Err(e) => state.theme_editor.notice = Some(StatusNotice::error(e)),
        }
    }
    if let Some(raw_json) = submit_import {
        match serde_json::from_str::<ThemeDefinition>(&raw_json) {
            Ok(mut def) => {
                if is_builtin_preset_name(&def.name) || def.name.trim().is_empty() {
                    def.name = "Imported Theme".to_owned();
                }
                match state.ui_prefs.theme_library.upsert_custom(def.clone()) {
                    Ok(()) => {
                        state.ui_prefs.theme_library.active_theme_name = def.name.clone();
                        state.theme_editor.load(def);
                        state.theme_editor.notice = Some(StatusNotice::success("Imported theme."));
                        actions.prefs_save_requested = true;
                        actions.theme_changed = true;
                        close = true;
                    }
                    Err(e) => state.theme_editor.notice = Some(StatusNotice::error(e)),
                }
            }
            Err(e) => {
                state.theme_editor.notice =
                    Some(StatusNotice::error(format!("Invalid theme JSON: {e}")));
            }
        }
    }

    if !open || close {
        state.theme_editor.dialog = ThemeDialogMode::None;
    }
}

fn show_misc(
    ui: &mut Ui,
    state: &mut AppState,
    palette: &ThemePalette,
    actions: &mut SettingsActions,
) {
    let current_mode = match state.stage {
        VaultStage::Unlocked { mode } | VaultStage::Locked { mode } => mode,
        VaultStage::FirstRun | VaultStage::Inspecting => ProtectorMode::Password,
    };

    icons::section_kicker(ui, "BROWSER ENGINE (ISOLATED LOGIN)", palette);
    ui.label(
        RichText::new("Used when adding accounts. Isolated profiles never read, touch, or delete your main browser data.")
            .size(FONT_SUB)
            .color(palette.muted),
    );
    ui.horizontal(|ui| {
        for choice in [
            PreferredBrowser::Default,
            PreferredBrowser::Chrome,
            PreferredBrowser::Firefox,
        ] {
            if icons::sharp_radio(
                ui,
                state.ui_prefs.preferred_browser == choice,
                choice.label(),
                palette,
            )
            .clicked()
            {
                state.ui_prefs.preferred_browser = choice;
                actions.prefs_save_requested = true;
            }
        }
    });

    ui.add_space(12.0);
    icons::section_kicker(ui, "ENCRYPTION", palette);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Current lock:")
                .size(FONT_BODY)
                .color(palette.muted),
        );
        let badge_color = match current_mode {
            ProtectorMode::Dpapi => crate::theme::BADGE_HARDWARE_ENCRYPTED,
            ProtectorMode::Password => crate::theme::BADGE_PASSWORD_ENCRYPTED,
        };
        palette.pill_frame(badge_color).show(ui, |ui| {
            ui.label(
                RichText::new(protector_mode_label(current_mode))
                    .color(badge_color)
                    .size(FONT_SUB),
            );
        });
    });
    ui.label(
        RichText::new(protector_mode_summary(current_mode))
            .size(FONT_SUB)
            .color(palette.muted),
    );
    ui.add_space(4.0);
    ui.add_sized(
        [ui.available_width().min(320.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.new_password)
            .password(true)
            .hint_text("New password (at least 8 characters)"),
    );
    ui.add_sized(
        [ui.available_width().min(320.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.confirm_new_password)
            .password(true)
            .hint_text("Repeat new password"),
    );
    ui.horizontal(|ui| {
        let label = match current_mode {
            ProtectorMode::Dpapi => "Switch Encryption to Password",
            ProtectorMode::Password => "Update Password",
        };
        if ui
            .add_enabled(
                !state.settings_form.busy,
                Button::new(RichText::new(label).size(FONT_BODY)),
            )
            .clicked()
        {
            match validate_new_password(
                &state.settings_form.new_password,
                &state.settings_form.confirm_new_password,
            ) {
                Ok(()) => {
                    let pw =
                        SecretString::new(std::mem::take(&mut state.settings_form.new_password));
                    state.settings_form.confirm_new_password.zeroize();
                    state.settings_form.busy = true;
                    state.settings_form.feedback = None;
                    actions
                        .commands
                        .push(WorkerCommand::MigrateToPassword { new_password: pw });
                }
                Err(msg) => state.settings_form.feedback = Some(StatusNotice::error(msg)),
            }
        }
        if current_mode == ProtectorMode::Password
            && ui
                .add_enabled(
                    !state.settings_form.busy && state.dpapi_available,
                    Button::new(RichText::new("Switch to Windows Lock").size(FONT_BODY)),
                )
                .clicked()
        {
            state.settings_form.clear_secrets();
            state.settings_form.busy = true;
            state.settings_form.feedback = None;
            actions.commands.push(WorkerCommand::MigrateToDpapi);
        }
    });

    ui.add_space(12.0);
    icons::section_kicker(ui, "DATA", palette);
    ui.label(
        RichText::new(state.data_dir.display().to_string())
            .monospace()
            .size(FONT_SUB)
            .color(palette.muted),
    );
    ui.horizontal(|ui| {
        if ui
            .button(RichText::new("Open Folder").size(FONT_BODY))
            .clicked()
        {
            match reveal_data_folder(&state.data_dir) {
                Ok(()) => {
                    state.settings_form.feedback = Some(StatusNotice::info("Opened data folder."));
                }
                Err(err) => {
                    state.settings_form.feedback = Some(StatusNotice::error(err));
                }
            }
        }
        if ui
            .button(RichText::new("Copy Path").size(FONT_BODY))
            .clicked()
        {
            actions.copy_text = Some(state.data_dir.display().to_string());
            state.settings_form.feedback = Some(StatusNotice::info("Copied data folder path."));
        }
    });

    ui.add_space(6.0);
    ui.add_sized(
        [ui.available_width().min(380.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.backup_export_path)
            .hint_text("Output path for .ramv1 backup"),
    );
    ui.add_sized(
        [ui.available_width().min(320.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.backup_export_password)
            .password(true)
            .hint_text("Backup password (8+ chars)"),
    );
    ui.add_sized(
        [ui.available_width().min(320.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.backup_export_confirm)
            .password(true)
            .hint_text("Repeat backup password"),
    );
    if ui
        .add_enabled(
            !state.settings_form.busy,
            Button::new(RichText::new("Export Accounts").size(FONT_BODY)),
        )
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
    ui.add_sized(
        [ui.available_width().min(380.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.backup_import_path)
            .hint_text("Path to .ramv1 backup file"),
    );
    ui.add_sized(
        [ui.available_width().min(320.0), 24.0],
        TextEdit::singleline(&mut state.settings_form.backup_import_password)
            .password(true)
            .hint_text("Backup password"),
    );
    icons::sharp_checkbox(
        ui,
        &mut state.settings_form.backup_import_replace,
        "Replace current list (unchecked = merge)",
        palette,
        false,
        FONT_BODY,
    );
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !state.settings_form.busy,
                Button::new(RichText::new("Import Accounts").size(FONT_BODY)),
            )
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

        // Destructive Wipe All Data button styled with ERROR text & DANGER_SURFACE border/hover
        let wipe_resp = icons::matte_button(
            ui,
            Vec2::new(112.0, 26.0),
            palette.input,
            palette.danger_surface,
            palette.danger_surface,
            palette.status_error,
            Some(Icon::Trash),
            palette.status_error,
            "Wipe All Data",
            palette.status_error,
            FONT_BODY,
            false,
            true,
            ROUNDING_CONTROL,
        );
        if wipe_resp.clicked() {
            state.active_modal = ActiveModal::ConfirmWipe;
        }
    });

    if let Some(feedback) = &state.settings_form.feedback {
        ui.add_space(4.0);
        ui.label(
            RichText::new(&feedback.message)
                .color(palette.notice_color(feedback.kind))
                .size(FONT_SUB),
        );
    }
    if state.settings_form.busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("Processing...")
                    .size(FONT_SUB)
                    .color(palette.muted),
            );
        });
    }
}

fn show_about(ui: &mut Ui, palette: &ThemePalette) {
    icons::section_kicker(ui, "ABOUT & SECURITY", palette);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        icons::paint(ui.painter(), rect, Icon::Heart, palette.accent_text);
        ui.label(
            RichText::new(format!(
                "Roblox Account Manager v{}",
                env!("CARGO_PKG_VERSION")
            ))
            .size(FONT_BODY)
            .strong()
            .color(palette.text),
        );
    });
    ui.label(
        RichText::new(
            "Clean-room Rust implementation (egui/eframe + glow). Licensed GPL-3.0-or-later.",
        )
        .size(FONT_SUB)
        .color(palette.muted),
    );
    ui.add_space(8.0);
    icons::section_kicker(ui, "SECURITY INVARIANTS", palette);
    for line in [
        "• Pure-Rust crypto & TLS (XChaCha20-Poly1305, Argon2id, rustls). Zero OpenSSL.",
        "• Strict Win32 API allowlist inside ram-win32 only. Zero unsafe outside ram-win32.",
        "• Zero secret logging: cookies, tickets, DEKs, KEKs, and passwords stay redacted.",
        "• Isolated browser login never reads, modifies, or deletes your main browser profiles.",
    ] {
        ui.label(RichText::new(line).size(FONT_SUB).color(palette.muted));
    }

    ui.add_space(8.0);
    icons::section_kicker(ui, "INTENTIONALLY OMITTED FEATURES", palette);
    ui.label(
        RichText::new(
            "Per security invariants, this build does not include Auto-Rejoin, Anti-AFK, \
             Headless window hiding, Handle64 handle closing, Kill All Roblox (process termination), \
             RAM boosting, automated Account Creator, plaintext Copy Cookie, or a WebSocket automation server.",
        )
        .size(FONT_SUB)
        .color(palette.muted),
    );
}
