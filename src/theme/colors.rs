//! Color roles and the built-in presets.

use std::fmt;
use std::ops::{Index, IndexMut};

use serde_json::{Map, Value};

pub const DEFAULT_THEME: &str = "default";
pub const THEME_SETTING: &str = "color_theme";
pub const ACCENT_SETTING: &str = "accent_color";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const WHITE: Self = Self(255, 255, 255);

    /// Accepts exactly `#RRGGBB`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some(Self((value >> 16) as u8, (value >> 8) as u8, value as u8))
    }

    const fn hex(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    pub fn mix(self, other: Self, amount: f64) -> Self {
        let channel = |a: u8, b: u8| {
            let (a, b) = (f64::from(a), f64::from(b));
            (a + (b - a) * amount).round_ties_even().clamp(0.0, 255.0) as u8
        };
        Self(
            channel(self.0, other.0),
            channel(self.1, other.1),
            channel(self.2, other.2),
        )
    }

    pub fn luminance(self) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }

    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn readable_on(self, background: Self) -> Self {
        let mut amount = 0.45;
        let mut candidate = self.mix(Self::WHITE, amount);
        while candidate.contrast(background) < 4.5 && amount < 1.0 {
            amount = f64::min(1.0, amount + 0.05);
            candidate = self.mix(Self::WHITE, amount);
        }
        candidate
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

impl fmt::Debug for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// What a color is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Bg,
    Panel,
    Input,
    Text,
    Muted,
    Line,
    Select,
    Note,
    Accent,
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

impl Role {
    pub const COUNT: usize = 19;

    /// Colors a theme is built from.
    pub const BASE: [Self; 9] = [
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

    /// Colors worked out from the base colors unless they were changed by hand.
    pub const DERIVED: [Self; 10] = [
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

    pub fn all() -> impl Iterator<Item = Self> {
        Self::BASE.into_iter().chain(Self::DERIVED)
    }

    /// The name the user sees.
    pub fn label(self) -> &'static str {
        match self {
            Self::Bg => "Background",
            Self::Panel => "Surface",
            Self::Input => "Input",
            Self::Text => "Text",
            Self::Muted => "Muted text",
            Self::Line => "Border",
            Self::Select => "Selection",
            Self::Note => "Note text",
            Self::Accent => "Accent",
            Self::Hover => "Hover",
            Self::Pressed => "Pressed",
            Self::Raised => "Raised",
            Self::AccentHover => "Accent hover",
            Self::AccentPressed => "Accent pressed",
            Self::AccentBright => "Accent bright",
            Self::AccentSoft => "Accent soft",
            Self::AccentText => "Accent text",
            Self::AccentDeep => "Accent deep",
            Self::OnAccent => "On accent",
        }
    }

    pub fn name(self) -> &'static str {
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

    pub fn from_name(name: &str) -> Option<Self> {
        Self::all().find(|role| role.name() == name)
    }

    pub fn is_derived(self) -> bool {
        Self::DERIVED.contains(&self)
    }

    /// Base colors a derived color is worked out from.
    pub fn dependencies(self) -> &'static [Self] {
        match self {
            Self::Hover | Self::Raised => &[Self::Input, Self::Text],
            Self::Pressed => &[Self::Input, Self::Bg],
            Self::AccentHover | Self::AccentPressed | Self::AccentBright | Self::OnAccent => {
                &[Self::Accent]
            }
            Self::AccentSoft | Self::AccentText | Self::AccentDeep => &[Self::Accent, Self::Bg],
            _ => &[],
        }
    }
}

/// One color for every role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette([Rgb; Role::COUNT]);

impl Index<Role> for Palette {
    type Output = Rgb;

    fn index(&self, role: Role) -> &Rgb {
        &self.0[role as usize]
    }
}

impl IndexMut<Role> for Palette {
    fn index_mut(&mut self, role: Role) -> &mut Rgb {
        &mut self.0[role as usize]
    }
}

impl Palette {
    /// Hover, pressed, raised and accent shades that fit the base colors.
    pub fn derive(&self, role: Role) -> Rgb {
        let black = Rgb(0, 0, 0);
        let (bg, input, text) = (self[Role::Bg], self[Role::Input], self[Role::Text]);
        let accent = self[Role::Accent];
        match role {
            Role::Hover => input.mix(text, 0.14),
            Role::Pressed => input.mix(bg, 0.55),
            Role::Raised => input.mix(text, 0.07),
            Role::AccentHover => accent.mix(Rgb::WHITE, 0.15),
            Role::AccentPressed => accent.mix(black, 0.15),
            Role::AccentBright => accent.mix(Rgb::WHITE, 0.10),
            Role::AccentSoft => bg.mix(accent, 0.55),
            Role::AccentText => accent.readable_on(bg),
            Role::AccentDeep => bg.mix(accent, 0.14),
            Role::OnAccent => {
                let dark = Rgb(0x10, 0x10, 0x10);
                if accent.contrast(Rgb::WHITE) >= accent.contrast(dark) {
                    Rgb::WHITE
                } else {
                    dark
                }
            }
            base => self[base],
        }
    }

    pub fn to_json(&self) -> Value {
        Value::Object(
            Role::all()
                .map(|role| (role.name().to_owned(), self[role].to_string().into()))
                .collect(),
        )
    }

    /// Needs exactly the supported roles with valid colors.
    pub fn from_json(value: &Value) -> Result<Self, PaletteError> {
        let colors: &Map<String, Value> = value.as_object().ok_or(PaletteError::Incomplete)?;
        if colors.len() != Role::COUNT || !Role::all().all(|role| colors.contains_key(role.name()))
        {
            return Err(PaletteError::Incomplete);
        }
        let mut palette = Self([Rgb(0, 0, 0); Role::COUNT]);
        for role in Role::all() {
            palette[role] = colors[role.name()]
                .as_str()
                .and_then(Rgb::parse)
                .ok_or(PaletteError::InvalidColor)?;
        }
        Ok(palette)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteError {
    Incomplete,
    InvalidColor,
}

pub struct Preset {
    pub key: &'static str,
    pub label: &'static str,
    /// In the order of [`Role::BASE`].
    base: [u32; 9],
    /// The first nine of [`Role::DERIVED`], when they are not worked out.
    explicit: Option<[u32; 9]>,
}

pub const PRESETS: [Preset; 8] = [
    Preset {
        key: "default",
        label: "Default",
        base: [
            0x0E0E0E, 0x151515, 0x1A1A1A, 0xEDEDED, 0xAAAAAA, 0x242424, 0x2A2A2A, 0xD6BB7D,
            0x0078D7,
        ],
        explicit: Some([
            0x3A3A3A, 0x1E1E1E, 0x2E2E2E, 0x1A8FE0, 0x006DC4, 0x3A7BD5, 0x3A5A9A, 0x5DBBFF,
            0x0A1A2A,
        ]),
    },
    Preset {
        key: "midnight",
        label: "Midnight",
        base: [
            0x0B0F1A, 0x111827, 0x172033, 0xE6EDF7, 0x9AA7BD, 0x223049, 0x1F2C47, 0xE3C98B,
            0x4C8DFF,
        ],
        explicit: None,
    },
    Preset {
        key: "amoled",
        label: "AMOLED Black",
        base: [
            0x000000, 0x080808, 0x101010, 0xF2F2F2, 0xA0A0A0, 0x1E1E1E, 0x1A1A1A, 0xD6BB7D,
            0x00A3FF,
        ],
        explicit: None,
    },
    Preset {
        key: "nord",
        label: "Nord",
        base: [
            0x2E3440, 0x343B49, 0x3B4252, 0xECEFF4, 0xB4BED0, 0x4C566A, 0x434C5E, 0xEBCB8B,
            0x88C0D0,
        ],
        explicit: None,
    },
    Preset {
        key: "dracula",
        label: "Dracula",
        base: [
            0x1E1F29, 0x282A36, 0x2F3142, 0xF8F8F2, 0xB4B8CC, 0x3B3E52, 0x44475A, 0xF1FA8C,
            0xBD93F9,
        ],
        explicit: None,
    },
    Preset {
        key: "solarized",
        label: "Solarized Dark",
        base: [
            0x002B36, 0x073642, 0x0B3E4B, 0xEEE8D5, 0x9CAAAA, 0x14515F, 0x18505E, 0xD9A520,
            0x268BD2,
        ],
        explicit: None,
    },
    Preset {
        key: "forest",
        label: "Forest",
        base: [
            0x0D1411, 0x131D18, 0x19261F, 0xE4EFE8, 0x9DB3A6, 0x223229, 0x263A2F, 0xD8C48A,
            0x3FB68B,
        ],
        explicit: None,
    },
    Preset {
        key: "rose",
        label: "Rose",
        base: [
            0x160F13, 0x1E151A, 0x271B22, 0xF3E8EE, 0xB79AA8, 0x36242E, 0x3A2733, 0xE6C98F,
            0xE5557F,
        ],
        explicit: None,
    },
];

impl Preset {
    pub fn find(key: &str) -> Option<&'static Self> {
        PRESETS.iter().find(|preset| preset.key == key)
    }

    pub fn palette(&self, custom_accent: Option<Rgb>) -> Palette {
        let mut palette = Palette([Rgb(0, 0, 0); Role::COUNT]);
        for (role, value) in Role::BASE.into_iter().zip(self.base) {
            palette[role] = Rgb::hex(value);
        }
        if let Some(accent) = custom_accent {
            palette[Role::Accent] = accent;
        }
        for role in Role::DERIVED {
            palette[role] = palette.derive(role);
        }
        if let Some(explicit) = self.explicit {
            for (role, value) in Role::DERIVED.into_iter().zip(explicit) {
                let from_accent = role.dependencies().contains(&Role::Accent);
                if !from_accent || custom_accent.is_none() {
                    palette[role] = Rgb::hex(value);
                }
            }
        }
        palette
    }
}

/// The palette chosen by the old `color_theme` and `accent_color` settings.
pub fn resolve_colors(settings: &Map<String, Value>) -> Palette {
    let preset = settings
        .get(THEME_SETTING)
        .and_then(Value::as_str)
        .and_then(Preset::find)
        .unwrap_or(&PRESETS[0]);
    let accent = settings
        .get(ACCENT_SETTING)
        .and_then(Value::as_str)
        .and_then(Rgb::parse);
    preset.palette(accent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn default_palette_is_unchanged() {
        let colors = resolve_colors(&Map::new());
        assert_eq!(colors[Role::Bg].to_string(), "#0E0E0E");
        assert_eq!(colors[Role::AccentText].to_string(), "#5DBBFF");
        assert_eq!(colors[Role::Hover].to_string(), "#3A3A3A");
        assert_eq!(colors[Role::OnAccent].to_string(), "#FFFFFF");
    }

    #[test]
    fn custom_accent_recolors_the_accent_family_only() {
        let colors = resolve_colors(&settings(json!({"accent_color": "#ff0000"})));
        assert_eq!(colors[Role::Accent].to_string(), "#FF0000");
        assert_ne!(colors[Role::AccentText].to_string(), "#5DBBFF");
        assert_eq!(colors[Role::Hover].to_string(), "#3A3A3A");
    }

    #[test]
    fn unknown_values_fall_back() {
        let default = resolve_colors(&Map::new());
        for bad in [
            json!({"color_theme": "nope"}),
            json!({"color_theme": 5, "accent_color": "red"}),
        ] {
            assert_eq!(resolve_colors(&settings(bad)), default);
        }
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("#GG0000"), None);
        assert_eq!(Rgb::parse("123456"), None);
    }

    #[test]
    fn text_is_readable_in_every_preset() {
        for preset in &PRESETS {
            let colors = preset.palette(None);
            for surface in [Role::Bg, Role::Panel, Role::Input] {
                assert!(
                    colors[Role::Text].contrast(colors[surface]) >= 7.0,
                    "{}",
                    preset.key
                );
                assert!(
                    colors[Role::Muted].contrast(colors[surface]) >= 4.5,
                    "{}",
                    preset.key
                );
            }
            assert!(
                colors[Role::AccentText].contrast(colors[Role::Bg]) >= 4.5,
                "{}",
                preset.key
            );
        }
    }

    #[test]
    fn palette_json_round_trip() {
        let palette = PRESETS[3].palette(None);
        assert_eq!(Palette::from_json(&palette.to_json()), Ok(palette));
        let mut broken = palette.to_json();
        broken["BG"] = json!("blue");
        assert_eq!(Palette::from_json(&broken), Err(PaletteError::InvalidColor));
        broken.as_object_mut().unwrap().remove("BG");
        assert_eq!(Palette::from_json(&broken), Err(PaletteError::Incomplete));
    }
}
