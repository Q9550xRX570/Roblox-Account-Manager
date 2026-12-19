//! Core domain models for accounts, groups, tags, presence, launch targets, and settings.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::secret::SecretString;

/// Current schema version for serialized [`VaultPayload`] values.
pub const VAULT_SCHEMA_VERSION: u32 = 1;

/// Stable local identifier for an [`AccountRecord`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AccountId(String);

impl AccountId {
    /// Construct an identifier from any string-like value.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Borrow the identifier as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for AccountId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for AccountId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// User-defined account group for organizing accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color_hex: Option<String>,
}

/// Short label attached to accounts for filtering and grouping.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Tag(String);

impl Tag {
    /// Create a normalized tag (trimmed; returns `None` if empty).
    pub fn new(raw: impl AsRef<str>) -> Option<Self> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(Self(trimmed.to_owned()))
        }
    }

    /// Borrow the tag label as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Observed Roblox account presence state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PresenceState {
    #[default]
    Offline,
    Online,
    InGame {
        #[serde(default)]
        place_id: Option<u64>,
        #[serde(default)]
        root_place_id: Option<u64>,
        #[serde(default)]
        job_id: Option<String>,
        #[serde(default)]
        last_location: Option<String>,
    },
    InStudio {
        #[serde(default)]
        last_location: Option<String>,
    },
    Invisible,
    Unknown,
}

/// Destination for launching a Roblox client session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaunchTarget {
    /// Join any public server for the given place ID.
    PlaceId { place_id: u64 },
    /// Join a specific public server instance by place ID and job ID.
    PlaceJob { place_id: u64, job_id: String },
    /// Join a private/VIP server using its link code (and optional resolved access code).
    PrivateServerLink {
        place_id: u64,
        link_code: String,
        #[serde(default)]
        access_code: Option<String>,
    },
}

/// UI theme identifier matching the palette tokens defined for `ram-app`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    DarkSlate,
    Light,
    Midnight,
}

/// Window tiling arrangement for arranging visible Roblox windows on a monitor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileLayout {
    #[default]
    Grid,
    Horizontal,
    Vertical,
    Cascade,
}

/// Previously launched Roblox experience shown in the Actions panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentPlace {
    pub place_id: u64,
    #[serde(default)]
    pub label: Option<String>,
}

/// User-configurable application settings stored inside the encrypted vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeId,
    pub multi_instance_enabled: bool,
    pub auto_lock_minutes: u32,
    pub default_tile_layout: TileLayout,
    pub tile_gap_px: i32,
    pub presence_poll_seconds: u64,
    #[serde(default)]
    pub recent_places: Vec<RecentPlace>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeId::DarkSlate,
            multi_instance_enabled: false,
            auto_lock_minutes: 15,
            default_tile_layout: TileLayout::Grid,
            tile_gap_px: 4,
            presence_poll_seconds: 60,
            recent_places: Vec::new(),
        }
    }
}

/// Stored account record inside the encrypted vault.
///
/// The `.ROBLOSECURITY` cookie is wrapped in [`SecretString`] so `Debug` output is always redacted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRecord {
    pub id: AccountId,
    pub user_id: u64,
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(with = "crate::secret::serde_secret")]
    pub cookie: SecretString,
    #[serde(default)]
    pub presence: PresenceState,
    #[serde(default)]
    pub created_at_unix: i64,
    #[serde(default)]
    pub updated_at_unix: i64,
    #[serde(default)]
    pub last_launched_unix: Option<i64>,
}

/// Root plaintext payload encrypted inside a `RAMV1` vault envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultPayload {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub accounts: Vec<AccountRecord>,
    #[serde(default)]
    pub groups: Vec<AccountGroup>,
    #[serde(default)]
    pub settings: AppSettings,
}

fn default_schema_version() -> u32 {
    VAULT_SCHEMA_VERSION
}

impl Default for VaultPayload {
    fn default() -> Self {
        Self {
            schema_version: VAULT_SCHEMA_VERSION,
            accounts: Vec::new(),
            groups: Vec::new(),
            settings: AppSettings::default(),
        }
    }
}
