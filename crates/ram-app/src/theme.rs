//! 19-token theme palette, WCAG contrast helpers, 8 built-in presets, custom Theme Library,
//! and sharp flat `egui::Visuals` builder faithfully recreating Evanovar's Roblox Account Manager
//! desktop utility aesthetic.

use egui::{
    Color32, CornerRadius, Frame, Margin, Shadow, Stroke, Style, Visuals, style::TextCursorStyle,
};
use ram_core::{PresenceState, ThemeId};
use serde::{Deserialize, Serialize};

use crate::state::NoticeKind;

// ---------------------------------------------------------------------------
// Geometry, spacing, and typography tokens
// ---------------------------------------------------------------------------

pub const WINDOW_MARGIN: i8 = 10;
pub const PANEL_PADDING: i8 = 10;
pub const ITEM_SPACING_X: f32 = 8.0;
pub const ITEM_SPACING_Y: f32 = 6.0;

/// Sharp default corners (`0px`) for windows, panels, nav tabs, buttons, inputs, menus, dialogs.
pub const ROUNDING_CARD: u8 = 0;
pub const ROUNDING_CONTROL: u8 = 0;
/// Explicit radius exceptions per the design spec:
pub const ROUNDING_BADGE: u8 = 3; // groupTab, group boxes, compact controls
pub const ROUNDING_TOOLTIP: u8 = 4; // floating tooltips, progress buttons
pub const ROUNDING_DRAG_PILL: u8 = 6; // floating drag-and-drop reorder preview pill
pub const ROUNDING_RADIO: u8 = 7; // circular 13x13 radio indicator

pub const TABLE_ROW_HEIGHT_COMPACT: f32 = 28.0;
pub const TABLE_ROW_HEIGHT_COMFORTABLE: f32 = 34.0;
pub const TABLE_HEADER_HEIGHT: f32 = 26.0;
pub const TITLE_BAR_HEIGHT: f32 = 32.0;
pub const RESIZE_GRIP_SIZE: f32 = 20.0;
pub const SETTINGS_SUBNAV_WIDTH: f32 = 120.0;
pub const RIGHT_PANEL_WIDTH: f32 = 252.0;
pub const GROUP_BAR_HEIGHT: f32 = 28.0;
pub const GROUP_TAB_HEIGHT: f32 = 20.0;

// Exact type scale (logical px)
pub const FONT_MODAL_TITLE: f32 = 15.0;
pub const FONT_SETUP_HEADER: f32 = 14.0;
pub const FONT_SECTION_HEADER: f32 = 13.0;
pub const FONT_TITLE_BAR: f32 = 12.0;
pub const FONT_BODY: f32 = 11.0;
pub const FONT_SUB: f32 = 10.0;
pub const FONT_MICRO: f32 = 9.0;
pub const FONT_BADGE: f32 = 8.0;

// ---------------------------------------------------------------------------
// 7 Fixed semantic status colors + encryption badge colors
// ---------------------------------------------------------------------------

pub const COLOR_SUCCESS: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71); // #2ECC71
pub const COLOR_WARNING: Color32 = Color32::from_rgb(0xE8, 0xA0, 0x20); // #E8A020
pub const COLOR_ERROR: Color32 = Color32::from_rgb(0xEF, 0x76, 0x76); // #EF7676
pub const COLOR_DANGER_SURFACE: Color32 = Color32::from_rgb(0x5A, 0x2A, 0x2A); // #5A2A2A
pub const COLOR_ON_DANGER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF); // #FFFFFF
pub const COLOR_SUCCESS_SURFACE: Color32 = Color32::from_rgb(0x1E, 0x4D, 0x1E); // #1E4D1E
pub const COLOR_SUCCESS_BORDER: Color32 = Color32::from_rgb(0x2E, 0x6D, 0x2E); // #2E6D2E

pub const BADGE_HARDWARE_ENCRYPTED: Color32 = Color32::from_rgb(0x90, 0xEE, 0x90); // #90EE90
pub const BADGE_PASSWORD_ENCRYPTED: Color32 = Color32::from_rgb(0x87, 0xCE, 0xEB); // #87CEEB
pub const BADGE_NOT_ENCRYPTED: Color32 = Color32::from_rgb(0xFF, 0xB6, 0xC1); // #FFB6C1

// ---------------------------------------------------------------------------
// Color math: linear RGB mix, WCAG relative luminance & contrast ratio
// ---------------------------------------------------------------------------

/// Linearly interpolate RGB channels between `a` and `b` by `t` in `[0.0, 1.0]`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| -> u8 {
        let v = f32::from(x) + (f32::from(y) - f32::from(x)) * t;
        v.round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

/// Apply an alpha byte to `c` without modifying RGB channels.
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// WCAG 2.1 relative luminance for an sRGB [`Color32`].
pub fn relative_luminance(c: Color32) -> f32 {
    let linearize = |channel: u8| -> f32 {
        let s = f32::from(channel) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linearize(c.r()) + 0.7152 * linearize(c.g()) + 0.0722 * linearize(c.b())
}

/// WCAG 2.1 contrast ratio between `a` and `b` (always `>= 1.0`, up to `21.0`).
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Compute `ACCENT_TEXT` by mixing `accent` toward `#FFFFFF` starting at `t = 0.45`,
/// stepping `+0.05` until WCAG contrast ratio against `bg` is `>= 4.5:1`.
pub fn compute_accent_text(accent: Color32, bg: Color32) -> Color32 {
    let mut t = 0.45_f32;
    while t <= 1.0001 {
        let candidate = mix(accent, Color32::WHITE, t);
        if contrast_ratio(candidate, bg) >= 4.5 {
            return candidate;
        }
        t += 0.05;
    }
    mix(accent, Color32::WHITE, 1.0)
}

/// Compute `ON_ACCENT` (`#FFFFFF` vs `#101010`, whichever has higher contrast on `accent`).
pub fn compute_on_accent(accent: Color32) -> Color32 {
    let dark_ink = Color32::from_rgb(0x10, 0x10, 0x10);
    if contrast_ratio(accent, Color32::WHITE) >= contrast_ratio(accent, dark_ink) {
        Color32::WHITE
    } else {
        dark_ink
    }
}

/// Format an RGB color as `#RRGGBB`.
pub fn color_to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

/// Parse `#RRGGBB` or `RRGGBB` into an opaque [`Color32`].
pub fn parse_hex_color(raw: &str) -> Option<Color32> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

/// Ease-out cubic curve for subtle desktop micro-animations.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

// ---------------------------------------------------------------------------
// 9 Base tokens + 10 Derived tokens (19 total)
// ---------------------------------------------------------------------------

/// The 9 base theme tokens stored as `#RRGGBB` strings for clean JSON import/export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseColorTokens {
    pub bg: String,
    pub panel: String,
    pub input: String,
    pub text: String,
    pub muted: String,
    pub line: String,
    pub select: String,
    pub note: String,
    pub accent: String,
}

impl BaseColorTokens {
    pub fn get(&self, role: ColorRole) -> Option<&str> {
        match role {
            ColorRole::Bg => Some(&self.bg),
            ColorRole::Panel => Some(&self.panel),
            ColorRole::Input => Some(&self.input),
            ColorRole::Text => Some(&self.text),
            ColorRole::Muted => Some(&self.muted),
            ColorRole::Line => Some(&self.line),
            ColorRole::Select => Some(&self.select),
            ColorRole::Note => Some(&self.note),
            ColorRole::Accent => Some(&self.accent),
            _ => None,
        }
    }

    pub fn set(&mut self, role: ColorRole, hex: String) {
        match role {
            ColorRole::Bg => self.bg = hex,
            ColorRole::Panel => self.panel = hex,
            ColorRole::Input => self.input = hex,
            ColorRole::Text => self.text = hex,
            ColorRole::Muted => self.muted = hex,
            ColorRole::Line => self.line = hex,
            ColorRole::Select => self.select = hex,
            ColorRole::Note => self.note = hex,
            ColorRole::Accent => self.accent = hex,
            _ => {}
        }
    }
}

/// Optional explicit overrides for the 10 derived interaction colors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DerivedColorOverrides {
    pub hover: Option<String>,
    pub pressed: Option<String>,
    pub raised: Option<String>,
    pub accent_hover: Option<String>,
    pub accent_pressed: Option<String>,
    pub accent_bright: Option<String>,
    pub accent_soft: Option<String>,
    pub accent_text: Option<String>,
    pub accent_deep: Option<String>,
    pub on_accent: Option<String>,
}

impl DerivedColorOverrides {
    pub fn get(&self, role: ColorRole) -> Option<&str> {
        match role {
            ColorRole::Hover => self.hover.as_deref(),
            ColorRole::Pressed => self.pressed.as_deref(),
            ColorRole::Raised => self.raised.as_deref(),
            ColorRole::AccentHover => self.accent_hover.as_deref(),
            ColorRole::AccentPressed => self.accent_pressed.as_deref(),
            ColorRole::AccentBright => self.accent_bright.as_deref(),
            ColorRole::AccentSoft => self.accent_soft.as_deref(),
            ColorRole::AccentText => self.accent_text.as_deref(),
            ColorRole::AccentDeep => self.accent_deep.as_deref(),
            ColorRole::OnAccent => self.on_accent.as_deref(),
            _ => None,
        }
    }

    pub fn set(&mut self, role: ColorRole, hex: Option<String>) {
        match role {
            ColorRole::Hover => self.hover = hex,
            ColorRole::Pressed => self.pressed = hex,
            ColorRole::Raised => self.raised = hex,
            ColorRole::AccentHover => self.accent_hover = hex,
            ColorRole::AccentPressed => self.accent_pressed = hex,
            ColorRole::AccentBright => self.accent_bright = hex,
            ColorRole::AccentSoft => self.accent_soft = hex,
            ColorRole::AccentText => self.accent_text = hex,
            ColorRole::AccentDeep => self.accent_deep = hex,
            ColorRole::OnAccent => self.on_accent = hex,
            _ => {}
        }
    }
}

/// Complete serializable theme definition stored in the Theme Library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDefinition {
    pub name: String,
    pub base: BaseColorTokens,
    #[serde(default)]
    pub overrides: DerivedColorOverrides,
    #[serde(default)]
    pub translucent_surfaces: bool,
    #[serde(default)]
    pub bg_dim_percent: u8,
    #[serde(default)]
    pub bg_blur_percent: u8,
}

/// Every role in the 19-token theme palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorRole {
    // 9 base roles
    Bg,
    Panel,
    Input,
    Text,
    Muted,
    Line,
    Select,
    Note,
    Accent,
    // 10 derived roles
    Hover,
    Pressed,
    Raised,
    AccentHover,
    AccentPressed,
    AccentBright,
    AccentSoft,
    AccentText,
    AccentDeep,
    OnAccent,
}

impl ColorRole {
    pub const BASE: [ColorRole; 9] = [
        Self::Bg,
        Self::Panel,
        Self::Input,
        Self::Text,
        Self::Muted,
        Self::Line,
        Self::Select,
        Self::Note,
        Self::Accent,
    ];

    pub const DERIVED: [ColorRole; 10] = [
        Self::Hover,
        Self::Pressed,
        Self::Raised,
        Self::AccentHover,
        Self::AccentPressed,
        Self::AccentBright,
        Self::AccentSoft,
        Self::AccentText,
        Self::AccentDeep,
        Self::OnAccent,
    ];

    pub const ALL: [ColorRole; 19] = [
        Self::Bg,
        Self::Panel,
        Self::Input,
        Self::Text,
        Self::Muted,
        Self::Line,
        Self::Select,
        Self::Note,
        Self::Accent,
        Self::Hover,
        Self::Pressed,
        Self::Raised,
        Self::AccentHover,
        Self::AccentPressed,
        Self::AccentBright,
        Self::AccentSoft,
        Self::AccentText,
        Self::AccentDeep,
        Self::OnAccent,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Bg => "BG",
            Self::Panel => "PANEL",
            Self::Input => "INPUT",
            Self::Text => "TEXT",
            Self::Muted => "MUTED",
            Self::Line => "LINE",
            Self::Select => "SELECT",
            Self::Note => "NOTE",
            Self::Accent => "ACCENT",
            Self::Hover => "HOVER",
            Self::Pressed => "PRESSED",
            Self::Raised => "RAISED",
            Self::AccentHover => "ACCENT_HOVER",
            Self::AccentPressed => "ACCENT_PRESSED",
            Self::AccentBright => "ACCENT_BRIGHT",
            Self::AccentSoft => "ACCENT_SOFT",
            Self::AccentText => "ACCENT_TEXT",
            Self::AccentDeep => "ACCENT_DEEP",
            Self::OnAccent => "ON_ACCENT",
        }
    }

    pub const fn is_derived(self) -> bool {
        !matches!(
            self,
            Self::Bg
                | Self::Panel
                | Self::Input
                | Self::Text
                | Self::Muted
                | Self::Line
                | Self::Select
                | Self::Note
                | Self::Accent
        )
    }
}

/// Built-in preset metadata table (all 8 presets from the design spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinPreset {
    pub name: &'static str,
    pub bg: &'static str,
    pub panel: &'static str,
    pub input: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub line: &'static str,
    pub select: &'static str,
    pub note: &'static str,
    pub accent: &'static str,
}

pub const BUILTIN_PRESETS: [BuiltinPreset; 8] = [
    BuiltinPreset {
        name: "Default",
        bg: "#0E0E0E",
        panel: "#151515",
        input: "#1A1A1A",
        text: "#EDEDED",
        muted: "#AAAAAA",
        line: "#242424",
        select: "#2A2A2A",
        note: "#D6BB7D",
        accent: "#0078D7",
    },
    BuiltinPreset {
        name: "Midnight",
        bg: "#0B0F1A",
        panel: "#111827",
        input: "#172033",
        text: "#E6EDF7",
        muted: "#9AA7BD",
        line: "#223049",
        select: "#1F2C47",
        note: "#E3C98B",
        accent: "#4C8DFF",
    },
    BuiltinPreset {
        name: "AMOLED Black",
        bg: "#000000",
        panel: "#080808",
        input: "#101010",
        text: "#F2F2F2",
        muted: "#A0A0A0",
        line: "#1E1E1E",
        select: "#1A1A1A",
        note: "#D6BB7D",
        accent: "#00A3FF",
    },
    BuiltinPreset {
        name: "Nord",
        bg: "#2E3440",
        panel: "#343B49",
        input: "#3B4252",
        text: "#ECEFF4",
        muted: "#B4BED0",
        line: "#4C566A",
        select: "#434C5E",
        note: "#EBCB8B",
        accent: "#88C0D0",
    },
    BuiltinPreset {
        name: "Dracula",
        bg: "#1E1F29",
        panel: "#282A36",
        input: "#2F3142",
        text: "#F8F8F2",
        muted: "#B4B8CC",
        line: "#3B3E52",
        select: "#44475A",
        note: "#F1FA8C",
        accent: "#BD93F9",
    },
    BuiltinPreset {
        name: "Solarized Dark",
        bg: "#002B36",
        panel: "#073642",
        input: "#0B3E4B",
        text: "#EEE8D5",
        muted: "#9CAAAA",
        line: "#14515F",
        select: "#18505E",
        note: "#D9A520",
        accent: "#268BD2",
    },
    BuiltinPreset {
        name: "Forest",
        bg: "#0D1411",
        panel: "#131D18",
        input: "#19261F",
        text: "#E4EFE8",
        muted: "#9DB3A6",
        line: "#223229",
        select: "#263A2F",
        note: "#D8C48A",
        accent: "#3FB68B",
    },
    BuiltinPreset {
        name: "Rose",
        bg: "#160F13",
        panel: "#1E151A",
        input: "#271B22",
        text: "#F3E8EE",
        muted: "#B79AA8",
        line: "#36242E",
        select: "#3A2733",
        note: "#E6C98F",
        accent: "#E5557F",
    },
];

impl BuiltinPreset {
    pub fn to_definition(self) -> ThemeDefinition {
        let overrides = if self.name == "Default" {
            DerivedColorOverrides {
                hover: Some("#3A3A3A".to_owned()),
                pressed: Some("#1E1E1E".to_owned()),
                raised: Some("#2E2E2E".to_owned()),
                accent_hover: Some("#1A8FE0".to_owned()),
                accent_pressed: Some("#006DC4".to_owned()),
                accent_bright: Some("#3A7BD5".to_owned()),
                accent_soft: Some("#3A5A9A".to_owned()),
                accent_text: Some("#5DBBFF".to_owned()),
                accent_deep: Some("#0A1A2A".to_owned()),
                on_accent: Some("#FFFFFF".to_owned()),
            }
        } else {
            DerivedColorOverrides::default()
        };
        ThemeDefinition {
            name: self.name.to_owned(),
            base: BaseColorTokens {
                bg: self.bg.to_owned(),
                panel: self.panel.to_owned(),
                input: self.input.to_owned(),
                text: self.text.to_owned(),
                muted: self.muted.to_owned(),
                line: self.line.to_owned(),
                select: self.select.to_owned(),
                note: self.note.to_owned(),
                accent: self.accent.to_owned(),
            },
            overrides,
            translucent_surfaces: false,
            bg_dim_percent: 45,
            bg_blur_percent: 30,
        }
    }
}

/// Returns `true` if `name` is one of the 8 immutable built-in presets.
pub fn is_builtin_preset_name(name: &str) -> bool {
    BUILTIN_PRESETS
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(name))
}

/// Look up a built-in preset by name (case-insensitive).
pub fn builtin_preset(name: &str) -> Option<ThemeDefinition> {
    BUILTIN_PRESETS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .map(|p| p.to_definition())
}

// ---------------------------------------------------------------------------
// Resolved 19-token palette (with opaque menu tokens + legacy aliases)
// ---------------------------------------------------------------------------

/// Resolved runtime color palette containing all 19 tokens, opaque popup copies,
/// 7 fixed semantic status colors, and convenience aliases matching existing views.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePalette {
    pub theme: ThemeId,
    pub dark_mode: bool,

    // 9 Base tokens
    pub bg: Color32,
    pub panel: Color32,
    pub input: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub select: Color32,
    pub note: Color32,
    pub accent: Color32,

    // 10 Derived tokens
    pub hover: Color32,
    pub pressed: Color32,
    pub raised: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub accent_bright: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub accent_deep: Color32,
    pub on_accent_token: Color32,

    // 100% opaque surface copies for menus, dropdown popups, and tooltips
    pub opaque_panel: Color32,
    pub opaque_select: Color32,

    // Legacy field aliases (kept in sync with the 19 tokens for clean compatibility)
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

    // Fixed semantic colors
    pub status_online: Color32,
    pub status_in_game: Color32,
    pub status_in_studio: Color32,
    pub status_offline: Color32,
    pub status_error: Color32,
    pub status_warning: Color32,
    pub danger_surface: Color32,
    pub on_danger: Color32,
    pub success_surface: Color32,
    pub success_border: Color32,
    pub selection_border_width: f32,
}

impl ThemePalette {
    /// Resolve all 19 tokens (plus translucent surface alphas if enabled) from a [`ThemeDefinition`].
    pub fn from_definition(def: &ThemeDefinition, legacy_id: ThemeId) -> Self {
        let fallback = BUILTIN_PRESETS[0];
        let p = |raw: &str, fb: &str| {
            parse_hex_color(raw)
                .or_else(|| parse_hex_color(fb))
                .unwrap_or(Color32::BLACK)
        };

        let base_bg = p(&def.base.bg, fallback.bg);
        let base_panel = p(&def.base.panel, fallback.panel);
        let base_input = p(&def.base.input, fallback.input);
        let text = p(&def.base.text, fallback.text);
        let muted = p(&def.base.muted, fallback.muted);
        let line = p(&def.base.line, fallback.line);
        let base_select = p(&def.base.select, fallback.select);
        let note = p(&def.base.note, fallback.note);
        let accent = p(&def.base.accent, fallback.accent);

        let ov = |opt: &Option<String>, computed: Color32| -> Color32 {
            opt.as_deref().and_then(parse_hex_color).unwrap_or(computed)
        };

        let base_hover = ov(&def.overrides.hover, mix(base_input, text, 0.14));
        let base_pressed = ov(&def.overrides.pressed, mix(base_input, base_bg, 0.55));
        let base_raised = ov(&def.overrides.raised, mix(base_input, text, 0.07));
        let accent_hover = ov(
            &def.overrides.accent_hover,
            mix(accent, Color32::WHITE, 0.15),
        );
        let accent_pressed = ov(
            &def.overrides.accent_pressed,
            mix(accent, Color32::BLACK, 0.15),
        );
        let accent_bright = ov(
            &def.overrides.accent_bright,
            mix(accent, Color32::WHITE, 0.10),
        );
        let accent_soft = ov(&def.overrides.accent_soft, mix(base_bg, accent, 0.55));
        let accent_text = ov(
            &def.overrides.accent_text,
            compute_accent_text(accent, base_bg),
        );
        let accent_deep = ov(&def.overrides.accent_deep, mix(base_bg, accent, 0.14));
        let on_accent_token = ov(&def.overrides.on_accent, compute_on_accent(accent));

        let (bg, panel, input, raised, select, hover, pressed) = if def.translucent_surfaces {
            (
                with_alpha(base_bg, 60),
                with_alpha(base_panel, 160),
                with_alpha(base_input, 180),
                with_alpha(base_raised, 185),
                with_alpha(base_select, 215),
                with_alpha(base_hover, 225),
                with_alpha(base_pressed, 225),
            )
        } else {
            (
                base_bg,
                base_panel,
                base_input,
                base_raised,
                base_select,
                base_hover,
                base_pressed,
            )
        };

        let dark_mode = relative_luminance(base_bg) < 0.5;
        let selection_border_width = if legacy_id == ThemeId::Midnight {
            1.5
        } else {
            1.0
        };

        Self {
            theme: legacy_id,
            dark_mode,
            bg,
            panel,
            input,
            text,
            muted,
            line,
            select,
            note,
            accent,
            hover,
            pressed,
            raised,
            accent_hover,
            accent_pressed,
            accent_bright,
            accent_soft,
            accent_text,
            accent_deep,
            on_accent_token,
            opaque_panel: base_panel,
            opaque_select: base_select,
            bg_canvas: bg,
            bg_surface: panel,
            bg_elevated: input,
            bg_raised: raised,
            border_subtle: line,
            border_strong: hover,
            text_primary: text,
            text_secondary: muted,
            text_muted: if dark_mode {
                mix(muted, base_bg, 0.22)
            } else {
                mix(muted, base_bg, 0.15)
            },
            text_note: note,
            status_online: if dark_mode {
                COLOR_SUCCESS
            } else {
                Color32::from_rgb(0x15, 0x80, 0x3D)
            },
            status_in_game: accent_text,
            status_in_studio: if dark_mode {
                COLOR_WARNING
            } else {
                Color32::from_rgb(0xB4, 0x53, 0x09)
            },
            status_offline: Color32::from_rgb(0x78, 0x78, 0x78),
            status_error: if dark_mode {
                COLOR_ERROR
            } else {
                Color32::from_rgb(0xB9, 0x1C, 0x1C)
            },
            status_warning: if dark_mode {
                COLOR_WARNING
            } else {
                Color32::from_rgb(0xB4, 0x53, 0x09)
            },
            danger_surface: COLOR_DANGER_SURFACE,
            on_danger: COLOR_ON_DANGER,
            success_surface: COLOR_SUCCESS_SURFACE,
            success_border: COLOR_SUCCESS_BORDER,
            selection_border_width,
        }
    }

    /// Resolve palette tokens for legacy [`ThemeId`] values (backward-compatible).
    pub fn for_theme(theme: ThemeId) -> Self {
        match theme {
            ThemeId::DarkSlate => Self::from_definition(&BUILTIN_PRESETS[0].to_definition(), theme),
            ThemeId::Midnight => Self::from_definition(&BUILTIN_PRESETS[1].to_definition(), theme),
            ThemeId::Light => {
                let def = ThemeDefinition {
                    name: "Light".to_owned(),
                    base: BaseColorTokens {
                        bg: "#F4F6F9".to_owned(),
                        panel: "#FFFFFF".to_owned(),
                        input: "#EAF0F6".to_owned(),
                        text: "#0F172A".to_owned(),
                        muted: "#475569".to_owned(),
                        line: "#CBD5E1".to_owned(),
                        select: "#DCE4EE".to_owned(),
                        note: "#92610E".to_owned(),
                        accent: "#0284C7".to_owned(),
                    },
                    overrides: DerivedColorOverrides {
                        accent_hover: Some("#0369A1".to_owned()),
                        accent_text: Some("#0284C7".to_owned()),
                        on_accent: Some("#FFFFFF".to_owned()),
                        ..DerivedColorOverrides::default()
                    },
                    translucent_surfaces: false,
                    bg_dim_percent: 45,
                    bg_blur_percent: 30,
                };
                Self::from_definition(&def, theme)
            }
        }
    }

    /// Fetch the resolved color for any of the 19 [`ColorRole`] entries.
    pub const fn role_color(&self, role: ColorRole) -> Color32 {
        match role {
            ColorRole::Bg => self.bg,
            ColorRole::Panel => self.panel,
            ColorRole::Input => self.input,
            ColorRole::Text => self.text,
            ColorRole::Muted => self.muted,
            ColorRole::Line => self.line,
            ColorRole::Select => self.select,
            ColorRole::Note => self.note,
            ColorRole::Accent => self.accent,
            ColorRole::Hover => self.hover,
            ColorRole::Pressed => self.pressed,
            ColorRole::Raised => self.raised,
            ColorRole::AccentHover => self.accent_hover,
            ColorRole::AccentPressed => self.accent_pressed,
            ColorRole::AccentBright => self.accent_bright,
            ColorRole::AccentSoft => self.accent_soft,
            ColorRole::AccentText => self.accent_text,
            ColorRole::AccentDeep => self.accent_deep,
            ColorRole::OnAccent => self.on_accent_token,
        }
    }

    /// WCAG contrast ratio between primary text and opaque surface background.
    pub fn text_surface_contrast(&self) -> f32 {
        contrast_ratio(self.text, self.opaque_panel)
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
            NoticeKind::Info => self.accent_text,
            NoticeKind::Success => self.status_online,
            NoticeKind::Warning => self.status_warning,
            NoticeKind::Error => self.status_error,
        }
    }

    /// Crisp sharp pill badge frame tinted with `fg`.
    pub fn pill_frame(&self, fg: Color32) -> Frame {
        let alpha = if self.dark_mode { 38 } else { 28 };
        let bg = with_alpha(fg, alpha);
        let stroke_alpha = if self.theme == ThemeId::Midnight {
            190
        } else {
            110
        };
        Frame::new()
            .fill(bg)
            .stroke(Stroke::new(1.0, with_alpha(fg, stroke_alpha)))
            .corner_radius(CornerRadius::same(ROUNDING_BADGE))
            .inner_margin(Margin::symmetric(6, 2))
    }

    /// Sharp flat section/group box frame (`1px solid LINE`, `0px` corners).
    pub fn card_frame(&self) -> Frame {
        Frame::new()
            .fill(self.panel)
            .stroke(Stroke::new(1.0, self.line))
            .corner_radius(CornerRadius::same(ROUNDING_CARD))
            .inner_margin(Margin::same(WINDOW_MARGIN))
    }

    /// `3px`-radius group box frame used for Settings / feature groups.
    pub fn group_box_frame(&self) -> Frame {
        Frame::new()
            .fill(self.panel)
            .stroke(Stroke::new(1.0, self.line))
            .corner_radius(CornerRadius::same(ROUNDING_BADGE))
            .inner_margin(Margin::same(10))
    }

    /// High-contrast foreground color for text placed directly on top of `accent`.
    pub const fn on_accent(&self) -> Color32 {
        self.on_accent_token
    }
}

/// Human-readable label for a [`ThemeId`].
pub const fn theme_label(theme: ThemeId) -> &'static str {
    match theme {
        ThemeId::DarkSlate => "Default",
        ThemeId::Light => "Light",
        ThemeId::Midnight => "Midnight",
    }
}

/// All legacy theme IDs in display order.
pub const ALL_THEMES: [ThemeId; 3] = [ThemeId::DarkSlate, ThemeId::Light, ThemeId::Midnight];

/// Persistent, non-secret UI theme library and preference state saved as `ui-settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeLibrary {
    pub active_theme_name: String,
    pub custom_themes: Vec<ThemeDefinition>,
}

impl Default for ThemeLibrary {
    fn default() -> Self {
        Self {
            active_theme_name: "Default".to_owned(),
            custom_themes: Vec::new(),
        }
    }
}

impl ThemeLibrary {
    /// List all theme names: 8 built-in presets followed by user custom themes.
    pub fn all_names(&self) -> Vec<String> {
        let mut names: Vec<String> = BUILTIN_PRESETS.iter().map(|p| p.name.to_owned()).collect();
        for c in &self.custom_themes {
            names.push(c.name.clone());
        }
        names
    }

    /// Resolve a theme definition by name (falls back to `Default`).
    pub fn get(&self, name: &str) -> ThemeDefinition {
        if let Some(c) = self
            .custom_themes
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
        {
            return c.clone();
        }
        builtin_preset(name).unwrap_or_else(|| BUILTIN_PRESETS[0].to_definition())
    }

    /// Resolve the currently active [`ThemeDefinition`].
    pub fn active_definition(&self) -> ThemeDefinition {
        self.get(&self.active_theme_name)
    }

    /// Insert or update a custom theme definition by name. Rejects overwriting built-ins.
    pub fn upsert_custom(&mut self, def: ThemeDefinition) -> Result<(), String> {
        let name = def.name.trim();
        if name.is_empty() {
            return Err("Theme name cannot be empty.".to_owned());
        }
        if is_builtin_preset_name(name) {
            return Err("Built-in presets are read-only. Click \"New\" to duplicate.".to_owned());
        }
        if let Some(existing) = self
            .custom_themes
            .iter_mut()
            .find(|t| t.name.eq_ignore_ascii_case(name))
        {
            *existing = def;
        } else {
            self.custom_themes.push(def);
        }
        Ok(())
    }

    /// Rename a custom theme.
    pub fn rename_custom(&mut self, old_name: &str, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("Theme name cannot be empty.".to_owned());
        }
        if is_builtin_preset_name(old_name) {
            return Err("Built-in presets cannot be renamed.".to_owned());
        }
        if is_builtin_preset_name(new_name) {
            return Err("Cannot use a built-in preset name.".to_owned());
        }
        if self.custom_themes.iter().any(|t| {
            !t.name.eq_ignore_ascii_case(old_name) && t.name.eq_ignore_ascii_case(new_name)
        }) {
            return Err(format!("Theme \"{new_name}\" already exists."));
        }
        let target = self
            .custom_themes
            .iter_mut()
            .find(|t| t.name.eq_ignore_ascii_case(old_name))
            .ok_or_else(|| "Custom theme not found.".to_owned())?;
        target.name = new_name.to_owned();
        if self.active_theme_name.eq_ignore_ascii_case(old_name) {
            self.active_theme_name = new_name.to_owned();
        }
        Ok(())
    }

    /// Delete a custom theme and fall back to `Default` if it was active.
    pub fn delete_custom(&mut self, name: &str) -> Result<(), String> {
        if is_builtin_preset_name(name) {
            return Err("Built-in presets cannot be deleted.".to_owned());
        }
        let before = self.custom_themes.len();
        self.custom_themes
            .retain(|t| !t.name.eq_ignore_ascii_case(name));
        if self.custom_themes.len() == before {
            return Err("Custom theme not found.".to_owned());
        }
        if self.active_theme_name.eq_ignore_ascii_case(name) {
            self.active_theme_name = "Default".to_owned();
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// egui Visuals & Style builders
// ---------------------------------------------------------------------------

/// Build an [`egui::Visuals`] configured directly from a resolved 19-token [`ThemePalette`].
pub fn build_visuals_from_palette(p: &ThemePalette) -> Visuals {
    let mut visuals = if p.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = p.dark_mode;
    visuals.override_text_color = Some(p.text);
    visuals.weak_text_color = Some(p.muted);
    visuals.hyperlink_color = p.accent_text;
    visuals.faint_bg_color = p.input;
    visuals.extreme_bg_color = p.bg;
    visuals.text_edit_bg_color = Some(p.input);
    visuals.warn_fg_color = p.status_warning;
    visuals.error_fg_color = p.status_error;

    visuals.panel_fill = p.bg;
    // Context menus, popups, dropdowns, and tooltips stay 100% opaque even in translucent mode.
    visuals.window_fill = p.opaque_panel;
    visuals.window_stroke = Stroke::new(1.0, p.line);
    visuals.window_corner_radius = CornerRadius::same(ROUNDING_CARD);
    visuals.menu_corner_radius = CornerRadius::same(ROUNDING_CARD);
    visuals.window_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark_mode { 120 } else { 35 }),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark_mode { 140 } else { 40 }),
    };

    visuals.code.bg_color = p.input;
    visuals.code.stroke = Stroke::new(1.0, p.line);
    visuals.code.text_color = Some(p.muted);

    visuals.table.striped = true;
    visuals.table.stripe_fill = Some(p.input);
    visuals.grid.striped = false;

    visuals.selection.bg_fill = p.opaque_select;
    visuals.selection.stroke = Stroke::new(p.selection_border_width, p.accent);
    visuals.text_cursor = TextCursorStyle {
        stroke: Stroke::new(1.5, p.accent),
        ..visuals.text_cursor
    };

    let sharp = CornerRadius::same(ROUNDING_CONTROL);
    let line_stroke = Stroke::new(1.0, p.line);
    let hover_stroke = Stroke::new(1.0, p.hover);
    let accent_stroke = Stroke::new(1.0, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.opaque_panel;
    visuals.widgets.noninteractive.weak_bg_fill = p.opaque_panel;
    visuals.widgets.noninteractive.bg_stroke = line_stroke;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.muted);
    visuals.widgets.noninteractive.corner_radius = sharp;

    visuals.widgets.inactive.bg_fill = p.input;
    visuals.widgets.inactive.weak_bg_fill = p.input;
    visuals.widgets.inactive.bg_stroke = line_stroke;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.inactive.corner_radius = sharp;

    visuals.widgets.hovered.bg_fill = p.opaque_select;
    visuals.widgets.hovered.weak_bg_fill = p.opaque_select;
    visuals.widgets.hovered.bg_stroke = hover_stroke;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.hovered.corner_radius = sharp;

    visuals.widgets.active.bg_fill = p.pressed;
    visuals.widgets.active.weak_bg_fill = p.pressed;
    visuals.widgets.active.bg_stroke = accent_stroke;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.active.corner_radius = sharp;

    visuals.widgets.open.bg_fill = p.opaque_select;
    visuals.widgets.open.weak_bg_fill = p.opaque_select;
    visuals.widgets.open.bg_stroke = accent_stroke;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.open.corner_radius = sharp;

    visuals
}

/// Build an [`egui::Style`] combining [`build_visuals_from_palette`] and exact flat density spacing.
pub fn build_style_from_palette(p: &ThemePalette) -> Style {
    let mut style = Style {
        visuals: build_visuals_from_palette(p),
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(ITEM_SPACING_X, ITEM_SPACING_Y);
    style.spacing.window_margin = Margin::same(WINDOW_MARGIN);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.menu_margin = Margin::symmetric(0, 2);
    style.spacing.interact_size.y = 24.0;
    style.spacing.slider_rail_height = 4.0;
    style
}

/// Build an [`egui::Visuals`] configured from the legacy [`ThemeId`].
pub fn build_visuals(theme: ThemeId) -> Visuals {
    build_visuals_from_palette(&ThemePalette::for_theme(theme))
}

/// Build an [`egui::Style`] combining [`build_visuals`] and spacing tokens for `theme`.
pub fn build_style(theme: ThemeId) -> Style {
    build_style_from_palette(&ThemePalette::for_theme(theme))
}

/// Apply `theme` globally to `ctx`.
pub fn apply_theme(ctx: &egui::Context, theme: ThemeId) {
    ctx.set_global_style(build_style(theme));
}

/// Apply a resolved 19-token [`ThemePalette`] globally to `ctx`.
pub fn apply_palette(ctx: &egui::Context, palette: &ThemePalette) {
    ctx.set_global_style(build_style_from_palette(palette));
}
