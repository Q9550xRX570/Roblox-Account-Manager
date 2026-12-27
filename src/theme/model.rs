//! A theme as it is edited and stored.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::colors::{DEFAULT_THEME, Palette, PaletteError, Preset, Rgb, Role};
use crate::core::uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeError(pub String);

impl ThemeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ThemeError {}

/// Why something with a theme did not work, before it is explained to the user.
pub(super) enum Trouble {
    Known(ThemeError),
    Other(String),
}

impl Trouble {
    /// `context` says what did not work, for problems that do not explain themselves.
    pub fn explain(self, context: &str) -> ThemeError {
        match self {
            Self::Known(error) => error,
            Self::Other(error) => ThemeError(format!("{context}: {error}")),
        }
    }
}

impl From<ThemeError> for Trouble {
    fn from(error: ThemeError) -> Self {
        Self::Known(error)
    }
}

impl From<std::io::Error> for Trouble {
    fn from(error: std::io::Error) -> Self {
        Self::Other(error.to_string())
    }
}

impl From<serde_json::Error> for Trouble {
    fn from(error: serde_json::Error) -> Self {
        Self::Other(error.to_string())
    }
}

impl From<zip::result::ZipError> for Trouble {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Other(error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Background {
    pub enabled: bool,
    pub path: String,
    /// 0 to 100.
    pub blur: u8,
    /// 0 to 100.
    pub dim: u8,
    pub tint: Rgb,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            enabled: false,
            path: String::new(),
            blur: 0,
            dim: 35,
            tint: Rgb(0x18, 0x18, 0x18),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// `builtin:<preset>`, a UUID, or empty for a theme that was never saved.
    pub id: String,
    pub name: String,
    pub colors: Palette,
    pub background: Background,
    /// Derived colors that were changed by hand.
    pub customized: BTreeSet<Role>,
    /// The palette editing started from, for "reset".
    pub starting_colors: Palette,
    pub starting_customized: BTreeSet<Role>,
    pub recovery: BTreeMap<String, String>,
}

impl Default for Theme {
    fn default() -> Self {
        Self::builtin(DEFAULT_THEME).expect("the default preset exists")
    }
}

impl Theme {
    pub fn builtin(preset: &str) -> Result<Self, ThemeError> {
        let preset = Preset::find(preset).ok_or_else(|| {
            ThemeError::new("This built-in theme is unavailable. Choose another theme.")
        })?;
        let colors = preset.palette(None);
        Ok(Self {
            id: format!("builtin:{}", preset.key),
            name: preset.label.to_owned(),
            colors,
            background: Background::default(),
            customized: BTreeSet::new(),
            starting_colors: colors,
            starting_customized: BTreeSet::new(),
            recovery: BTreeMap::new(),
        })
    }

    pub fn is_builtin(&self) -> bool {
        self.id.starts_with("builtin:")
    }

    pub fn set_color(&mut self, role: Role, value: Rgb) {
        self.colors[role] = value;
        if role.is_derived() {
            self.customized.insert(role);
        } else {
            self.regenerate(role);
        }
    }

    pub fn reset_color(&mut self, role: Role) {
        self.colors[role] = self.starting_colors[role];
        if self.starting_customized.contains(&role) {
            self.customized.insert(role);
        } else {
            self.customized.remove(&role);
        }
        if !role.is_derived() {
            self.regenerate(role);
        }
    }

    fn regenerate(&mut self, changed: Role) {
        for derived in Role::DERIVED {
            let sources = derived.dependencies();
            if !sources.contains(&changed) || self.customized.contains(&derived) {
                continue;
            }
            let unchanged = sources
                .iter()
                .all(|r| self.colors[*r] == self.starting_colors[*r]);
            self.colors[derived] = if unchanged {
                self.starting_colors[derived]
            } else {
                self.colors.derive(derived)
            };
        }
    }

    pub fn validate(&self) -> Result<(), ThemeError> {
        if let Some(preset) = self.id.strip_prefix("builtin:") {
            if Preset::find(preset).is_none() {
                return Err(ThemeError::new("The built-in theme ID is unknown."));
            }
        } else if !self.id.is_empty() && !uuid::is_valid(&self.id) {
            return Err(ThemeError::new("The custom theme ID must be a valid UUID."));
        }
        if !(1..=80).contains(&self.name.trim().chars().count()) {
            return Err(ThemeError::new(
                "Enter a theme name between 1 and 80 characters.",
            ));
        }
        if self.background.path.contains('\0') {
            return Err(ThemeError::new("The background path is invalid."));
        }
        for (name, value) in [("blur", self.background.blur), ("dim", self.background.dim)] {
            if value > 100 {
                return Err(ThemeError::new(format!(
                    "Background {name} must be between 0 and 100."
                )));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<Value, ThemeError> {
        self.validate()?;
        let roles = |set: &BTreeSet<Role>| {
            let mut names: Vec<&str> = set.iter().map(|role| role.name()).collect();
            names.sort_unstable();
            names
        };
        let mut data = json!({
            "format": "ram-theme",
            "version": 1,
            "id": self.id,
            "name": self.name.trim(),
            "colors": self.colors.to_json(),
            "customized": roles(&self.customized),
            "starting_colors": self.starting_colors.to_json(),
            "starting_customized": roles(&self.starting_customized),
            "background": {
                "enabled": self.background.enabled,
                "path": self.background.path,
                "blur": self.background.blur,
                "dim": self.background.dim,
                "tint": self.background.tint.to_string(),
            },
        });
        if !self.recovery.is_empty() {
            data["recovery"] = json!(self.recovery);
        }
        Ok(data)
    }

    pub fn from_json(data: &Value) -> Result<Self, ThemeError> {
        let object = data.as_object();
        let version = object
            .and_then(|o| o.get("version"))
            .and_then(Value::as_i64);
        let (Some(object), Some(version)) = (object, version) else {
            return Err(ThemeError::new("Choose a valid RAM theme document."));
        };
        if object.get("format").and_then(Value::as_str) != Some("ram-theme") {
            return Err(ThemeError::new("Choose a valid RAM theme document."));
        }
        if version != 1 {
            return Err(ThemeError::new(
                "This theme version is unsupported. Update RAM before importing it.",
            ));
        }
        let incomplete =
            || ThemeError::new("The theme document is incomplete or contains invalid fields.");
        let theme = Self {
            id: match object.get("id") {
                None => String::new(),
                Some(id) => id
                    .as_str()
                    .ok_or_else(|| ThemeError::new("The theme ID is invalid."))?
                    .to_owned(),
            },
            name: match object.get("name") {
                Some(Value::String(name)) => name.trim().to_owned(),
                Some(_) => {
                    return Err(ThemeError::new(
                        "Enter a theme name between 1 and 80 characters.",
                    ));
                }
                None => return Err(incomplete()),
            },
            colors: palette(object, "colors", "palette")?,
            background: background(object.get("background").ok_or_else(incomplete)?)?,
            customized: roles(object, "customized", "customized colors")?,
            starting_colors: palette(object, "starting_colors", "starting palette")?,
            starting_customized: roles(
                object,
                "starting_customized",
                "starting customized colors",
            )?,
            recovery: match object.get("recovery") {
                None => BTreeMap::new(),
                Some(value) => serde_json::from_value(value.clone())
                    .map_err(|_| ThemeError::new("The recovery information is invalid."))?,
            },
        };
        theme.validate()?;
        Ok(theme)
    }
}

fn palette(object: &Map<String, Value>, key: &str, label: &str) -> Result<Palette, ThemeError> {
    let value = object.get(key).ok_or_else(|| {
        ThemeError::new("The theme document is incomplete or contains invalid fields.")
    })?;
    Palette::from_json(value).map_err(|error| {
        ThemeError(match error {
            PaletteError::Incomplete => {
                format!("The {label} must contain every supported color role.")
            }
            PaletteError::InvalidColor => {
                format!("The {label} contains an invalid color. Use six-digit hexadecimal colors.")
            }
        })
    })
}

fn roles(
    object: &Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<BTreeSet<Role>, ThemeError> {
    let incomplete =
        || ThemeError::new("The theme document is incomplete or contains invalid fields.");
    let names = object
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(incomplete)?;
    let mut set = BTreeSet::new();
    for name in names {
        let name = name.as_str().ok_or_else(incomplete)?;
        let role = Role::from_name(name)
            .filter(|role| role.is_derived())
            .ok_or_else(|| {
                ThemeError(format!(
                    "The {label} contains an unsupported advanced color role."
                ))
            })?;
        set.insert(role);
    }
    Ok(set)
}

fn background(value: &Value) -> Result<Background, ThemeError> {
    let incomplete =
        || ThemeError::new("The theme document is incomplete or contains invalid fields.");
    let object = value.as_object().ok_or_else(incomplete)?;
    let field = |key: &str| object.get(key).ok_or_else(incomplete);
    let amount = |key: &str| -> Result<u8, ThemeError> {
        field(key)?
            .as_i64()
            .filter(|value| (0..=100).contains(value))
            .map(|value| value as u8)
            .ok_or_else(|| ThemeError(format!("Background {key} must be between 0 and 100.")))
    };
    Ok(Background {
        enabled: field("enabled")?
            .as_bool()
            .ok_or_else(|| ThemeError::new("The background settings are invalid."))?,
        path: field("path")?
            .as_str()
            .ok_or_else(|| ThemeError::new("The background path is invalid."))?
            .to_owned(),
        blur: amount("blur")?,
        dim: amount("dim")?,
        tint: field("tint")?
            .as_str()
            .and_then(Rgb::parse)
            .ok_or_else(|| {
                ThemeError::new("The surface tint must be a six-digit hexadecimal color.")
            })?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_a_base_color_updates_only_untouched_shades() {
        let mut theme = Theme::builtin("default").unwrap();
        theme.set_color(Role::Hover, Rgb(1, 2, 3));
        theme.set_color(Role::Input, Rgb(0x30, 0x30, 0x30));
        assert_eq!(theme.colors[Role::Hover], Rgb(1, 2, 3));
        assert_eq!(
            theme.colors[Role::Raised],
            Rgb(0x30, 0x30, 0x30).mix(Rgb(0xED, 0xED, 0xED), 0.07)
        );

        theme.reset_color(Role::Input);
        assert_eq!(
            theme.colors[Role::Raised],
            theme.starting_colors[Role::Raised]
        );
        theme.reset_color(Role::Hover);
        assert_eq!(theme.colors, theme.starting_colors);
        assert!(theme.customized.is_empty());
    }

    #[test]
    fn document_round_trip() {
        let mut theme = Theme::builtin("nord").unwrap();
        theme.id = "2f1c1c5e-6a5e-4a0c-9a3e-0f7f6c1f9f10".into();
        theme.name = "  Mine ".into();
        theme.set_color(Role::AccentText, Rgb(9, 9, 9));
        theme.background = Background {
            enabled: true,
            path: "a.png".into(),
            blur: 5,
            dim: 100,
            tint: Rgb(1, 1, 1),
        };
        let read = Theme::from_json(&theme.to_json().unwrap()).unwrap();
        assert_eq!(read.name, "Mine");
        assert_eq!(read.colors, theme.colors);
        assert_eq!(read.customized, theme.customized);
        assert_eq!(read.background, theme.background);
    }

    #[test]
    fn invalid_documents_are_refused_with_a_reason() {
        let good = Theme::builtin("rose").unwrap().to_json().unwrap();
        let broken = |change: &dyn Fn(&mut Value)| {
            let mut value = good.clone();
            change(&mut value);
            Theme::from_json(&value).unwrap_err().0
        };
        assert!(broken(&|v| v["version"] = json!(2)).contains("unsupported"));
        assert!(broken(&|v| v["id"] = json!("../evil")).contains("UUID"));
        assert!(broken(&|v| v["name"] = json!("   ")).contains("80 characters"));
        assert!(broken(&|v| v["background"]["blur"] = json!(101)).contains("blur"));
        assert!(broken(&|v| v["customized"] = json!(["BG"])).contains("advanced color role"));
        assert!(broken(&|v| v["colors"]["BG"] = json!("red")).contains("invalid color"));
        assert!(
            Theme::from_json(&json!([]))
                .unwrap_err()
                .0
                .contains("valid RAM theme")
        );
    }
}
