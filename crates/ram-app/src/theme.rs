//! Theme palette and `egui::Visuals` builder synced with Drive `ui-palette.md`.
//!
//! Supported themes (`ram_core::ThemeId`):
//! - `DarkSlate` (default): low-glare slate surfaces, cool cyan accent, muted borders.
//! - `Light`: neutral off-white surfaces, high-legibility dark ink.
//! - `Midnight`: true-dark high-contrast surfaces with vivid badges and 2px focus ring.

use egui::{
    Color32, CornerRadius, Frame, Margin, Shadow, Stroke, Style, Visuals, style::TextCursorStyle,
};
use ram_core::{PresenceState, ThemeId};

use crate::state::NoticeKind;

/// Spacing, rounding, and density constants aligned with the crisp desktop dashboard aesthetic.
pub const WINDOW_MARGIN: i8 = 12;
pub const PANEL_PADDING: i8 = 10;
pub const ITEM_SPACING_X: f32 = 8.0;
pub const ITEM_SPACING_Y: f32 = 6.0;
pub const ROUNDING_CARD: u8 = 2;
pub const ROUNDING_CONTROL: u8 = 0;
pub const ROUNDING_BADGE: u8 = 3;
pub const TABLE_ROW_HEIGHT_COMPACT: f32 = 28.0;
pub const TABLE_ROW_HEIGHT_COMFORTABLE: f32 = 34.0;
pub const TABLE_HEADER_HEIGHT: f32 = 26.0;

/// Exact color tokens for a [`ThemeId`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePalette {
    pub theme: ThemeId,
    pub dark_mode: bool,
    pub bg_canvas: Color32,
    pub bg_surface: Color32,
    pub bg_elevated: Color32,
    pub bg_raised: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_note: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_text: Color32,
    pub status_online: Color32,
    pub status_in_game: Color32,
    pub status_in_studio: Color32,
    pub status_offline: Color32,
    pub status_error: Color32,
    pub status_warning: Color32,
    pub selection_border_width: f32,
}

impl ThemePalette {
    /// Resolve palette tokens for `theme`.
    pub const fn for_theme(theme: ThemeId) -> Self {
        match theme {
            // Matte charcoal palette inspired by evanovar/RobloxAccountManager default theme
            ThemeId::DarkSlate => Self {
                theme,
                dark_mode: true,
                bg_canvas: Color32::from_rgb(0x0E, 0x0E, 0x0E), // #0E0E0E (center BG)
                bg_surface: Color32::from_rgb(0x15, 0x15, 0x15), // #151515 (nav & right PANEL)
                bg_elevated: Color32::from_rgb(0x1A, 0x1A, 0x1A), // #1A1A1A (INPUT / buttons / list)
                bg_raised: Color32::from_rgb(0x2E, 0x2E, 0x2E),   // #2E2E2E (active tab RAISED)
                border_subtle: Color32::from_rgb(0x24, 0x24, 0x24), // #242424 (hairline LINE)
                border_strong: Color32::from_rgb(0x3A, 0x3A, 0x3A), // #3A3A3A (HOVER / active border)
                text_primary: Color32::from_rgb(0xED, 0xED, 0xED),  // #EDEDED
                text_secondary: Color32::from_rgb(0xAA, 0xAA, 0xAA), // #AAAAAA
                text_muted: Color32::from_rgb(0x88, 0x88, 0x88),    // #888888
                text_note: Color32::from_rgb(0xD6, 0xBB, 0x7D),     // #D6BB7D (warm gold alias)
                accent: Color32::from_rgb(0x00, 0x78, 0xD7),        // #0078D7
                accent_hover: Color32::from_rgb(0x1A, 0x8F, 0xE0),  // #1A8FE0
                accent_text: Color32::from_rgb(0x5D, 0xBB, 0xFF),   // #5DBBFF
                status_online: Color32::from_rgb(0x4A, 0xDE, 0x80), // #4ADE80
                status_in_game: Color32::from_rgb(0x5D, 0xBB, 0xFF), // #5DBBFF
                status_in_studio: Color32::from_rgb(0xF5, 0x9E, 0x0B), // #F59E0B
                status_offline: Color32::from_rgb(0x78, 0x78, 0x78), // #787878
                status_error: Color32::from_rgb(0xEF, 0x44, 0x44),  // #EF4444
                status_warning: Color32::from_rgb(0xF5, 0x9E, 0x0B), // #F59E0B
                selection_border_width: 1.0,
            },
            ThemeId::Light => Self {
                theme,
                dark_mode: false,
                bg_canvas: Color32::from_rgb(0xF4, 0xF6, 0xF9), // #F4F6F9
                bg_surface: Color32::from_rgb(0xFF, 0xFF, 0xFF), // #FFFFFF
                bg_elevated: Color32::from_rgb(0xEA, 0xF0, 0xF6), // #EAF0F6
                bg_raised: Color32::from_rgb(0xDC, 0xE4, 0xEE), // #DCE4EE
                border_subtle: Color32::from_rgb(0xCB, 0xD5, 0xE1), // #CBD5E1
                border_strong: Color32::from_rgb(0x94, 0xA3, 0xB8), // #94A3B8
                text_primary: Color32::from_rgb(0x0F, 0x17, 0x2A), // #0F172A
                text_secondary: Color32::from_rgb(0x47, 0x55, 0x69), // #475569
                text_muted: Color32::from_rgb(0x64, 0x74, 0x8B), // #64748B
                text_note: Color32::from_rgb(0x92, 0x61, 0x0E), // #92610E
                accent: Color32::from_rgb(0x02, 0x84, 0xC7),    // #0284C7
                accent_hover: Color32::from_rgb(0x03, 0x69, 0xA1), // #0369A1
                accent_text: Color32::from_rgb(0x02, 0x84, 0xC7), // #0284C7
                status_online: Color32::from_rgb(0x15, 0x80, 0x3D), // #15803D
                status_in_game: Color32::from_rgb(0x03, 0x69, 0xA1), // #0369A1
                status_in_studio: Color32::from_rgb(0xB4, 0x53, 0x09), // #B45309
                status_offline: Color32::from_rgb(0x64, 0x74, 0x8B), // #64748B
                status_error: Color32::from_rgb(0xB9, 0x1C, 0x1C), // #B91C1C
                status_warning: Color32::from_rgb(0xB4, 0x53, 0x09), // #B45309
                selection_border_width: 1.0,
            },
            ThemeId::Midnight => Self {
                theme,
                dark_mode: true,
                bg_canvas: Color32::from_rgb(0x0B, 0x0F, 0x1A), // #0B0F1A
                bg_surface: Color32::from_rgb(0x11, 0x18, 0x27), // #111827
                bg_elevated: Color32::from_rgb(0x17, 0x20, 0x33), // #172033
                bg_raised: Color32::from_rgb(0x1F, 0x2C, 0x47), // #1F2C47
                border_subtle: Color32::from_rgb(0x22, 0x30, 0x49), // #223049
                border_strong: Color32::from_rgb(0x3D, 0x52, 0x75), // #3D5275
                text_primary: Color32::from_rgb(0xE6, 0xED, 0xF7), // #E6EDF7
                text_secondary: Color32::from_rgb(0x9A, 0xA7, 0xBD), // #9AA7BD
                text_muted: Color32::from_rgb(0x7B, 0x8B, 0xA6), // #7B8BA6
                text_note: Color32::from_rgb(0xE3, 0xC9, 0x8B), // #E3C98B
                accent: Color32::from_rgb(0x4C, 0x8D, 0xFF),    // #4C8DFF
                accent_hover: Color32::from_rgb(0x73, 0xA6, 0xFF), // #73A6FF
                accent_text: Color32::from_rgb(0x7D, 0xB1, 0xFF), // #7DB1FF
                status_online: Color32::from_rgb(0x4A, 0xDE, 0x80), // #4ADE80
                status_in_game: Color32::from_rgb(0x38, 0xBD, 0xF8), // #38BDF8
                status_in_studio: Color32::from_rgb(0xFB, 0xBF, 0x24), // #FBBF24
                status_offline: Color32::from_rgb(0x94, 0xA3, 0xB8), // #94A3B8
                status_error: Color32::from_rgb(0xF8, 0x71, 0x71), // #F87171
                status_warning: Color32::from_rgb(0xFC, 0xD3, 0x4D), // #FCD34D
                selection_border_width: 1.5,
            },
        }
    }

    /// Semantic foreground color for a [`PresenceState`].
    pub const fn presence_color(&self, presence: &PresenceState) -> Color32 {
        match presence {
            PresenceState::Online => self.status_online,
            PresenceState::InGame { .. } => self.status_in_game,
            PresenceState::InStudio { .. } => self.status_in_studio,
            PresenceState::Offline | PresenceState::Invisible => self.status_offline,
            PresenceState::Unknown => self.status_warning,
        }
    }

    /// Semantic foreground color for a [`NoticeKind`].
    pub const fn notice_color(&self, kind: NoticeKind) -> Color32 {
        match kind {
            NoticeKind::Info => self.accent,
            NoticeKind::Success => self.status_online,
            NoticeKind::Warning => self.status_warning,
            NoticeKind::Error => self.status_error,
        }
    }

    /// Crisp pill badge frame tinted with `fg`.
    pub fn pill_frame(&self, fg: Color32) -> Frame {
        let alpha = if self.dark_mode { 38 } else { 28 };
        let bg = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), alpha);
        let stroke_alpha = if self.theme == ThemeId::Midnight {
            190
        } else {
            110
        };
        Frame::new()
            .fill(bg)
            .stroke(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), stroke_alpha),
            ))
            .corner_radius(CornerRadius::same(ROUNDING_BADGE))
            .inner_margin(Margin::symmetric(8, 2))
    }

    /// Card/modal surface frame matching `ui-palette.md`.
    pub fn card_frame(&self) -> Frame {
        Frame::new()
            .fill(self.bg_surface)
            .stroke(Stroke::new(1.0, self.border_subtle))
            .corner_radius(CornerRadius::same(ROUNDING_CARD))
            .inner_margin(Margin::same(WINDOW_MARGIN))
    }

    /// High-contrast foreground color for text placed directly on top of `accent`.
    pub const fn on_accent(&self) -> Color32 {
        if self.dark_mode {
            Color32::from_rgb(0x05, 0x0A, 0x12)
        } else {
            Color32::WHITE
        }
    }
}

/// Human-readable label for a [`ThemeId`].
pub const fn theme_label(theme: ThemeId) -> &'static str {
    match theme {
        ThemeId::DarkSlate => "Dark Slate",
        ThemeId::Light => "Light",
        ThemeId::Midnight => "Midnight (High-Contrast)",
    }
}

/// All supported themes in display order.
pub const ALL_THEMES: [ThemeId; 3] = [ThemeId::DarkSlate, ThemeId::Light, ThemeId::Midnight];

/// Build an [`egui::Visuals`] configured from the `ui-palette.md` tokens for `theme`.
pub fn build_visuals(theme: ThemeId) -> Visuals {
    let p = ThemePalette::for_theme(theme);
    let mut visuals = if p.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = p.dark_mode;
    visuals.override_text_color = Some(p.text_primary);
    visuals.weak_text_color = Some(p.text_muted);
    visuals.hyperlink_color = p.accent;
    visuals.faint_bg_color = p.bg_elevated;
    visuals.extreme_bg_color = p.bg_canvas;
    visuals.text_edit_bg_color = Some(p.bg_canvas);
    visuals.warn_fg_color = p.status_warning;
    visuals.error_fg_color = p.status_error;

    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_surface;
    visuals.window_stroke = Stroke::new(p.selection_border_width, p.border_strong);
    visuals.window_corner_radius = CornerRadius::same(ROUNDING_CARD);
    visuals.menu_corner_radius = CornerRadius::same(ROUNDING_CONTROL);
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark_mode { 110 } else { 40 }),
    };

    visuals.code.bg_color = p.bg_elevated;
    visuals.code.stroke = Stroke::new(1.0, p.border_subtle);
    visuals.code.text_color = Some(p.text_secondary);

    visuals.table.striped = true;
    visuals.table.stripe_fill = Some(p.bg_elevated);
    visuals.grid.striped = false;

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        p.accent.r(),
        p.accent.g(),
        p.accent.b(),
        if p.dark_mode { 64 } else { 48 },
    );
    visuals.selection.stroke = Stroke::new(p.selection_border_width, p.accent);
    visuals.text_cursor = TextCursorStyle {
        stroke: Stroke::new(2.0, p.accent),
        ..visuals.text_cursor
    };

    let control_radius = CornerRadius::same(ROUNDING_CONTROL);
    let subtle_stroke = Stroke::new(1.0, p.border_subtle);
    let strong_stroke = Stroke::new(p.selection_border_width, p.border_strong);
    let accent_stroke = Stroke::new(p.selection_border_width, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = subtle_stroke;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = control_radius;

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_surface;
    visuals.widgets.inactive.bg_stroke = subtle_stroke;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = control_radius;

    visuals.widgets.hovered.bg_fill = p.bg_elevated;
    visuals.widgets.hovered.weak_bg_fill = p.bg_elevated;
    visuals.widgets.hovered.bg_stroke = accent_stroke;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.accent_hover);
    visuals.widgets.hovered.corner_radius = control_radius;

    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.bg_stroke = strong_stroke;
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, p.on_accent());
    visuals.widgets.active.corner_radius = control_radius;

    visuals.widgets.open.bg_fill = p.bg_elevated;
    visuals.widgets.open.weak_bg_fill = p.bg_elevated;
    visuals.widgets.open.bg_stroke = accent_stroke;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.corner_radius = control_radius;

    visuals
}

/// Build an [`egui::Style`] combining [`build_visuals`] and spacing tokens from `ui-palette.md`.
pub fn build_style(theme: ThemeId) -> Style {
    let mut style = Style {
        visuals: build_visuals(theme),
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(ITEM_SPACING_X, ITEM_SPACING_Y);
    style.spacing.window_margin = Margin::same(WINDOW_MARGIN);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 24.0;
    style
}

/// Apply `theme` globally to `ctx`.
pub fn apply_theme(ctx: &egui::Context, theme: ThemeId) {
    ctx.set_global_style(build_style(theme));
}
