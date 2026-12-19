//! Pure-Rust domain models, redacted secret types, tiling geometry, and core traits.

pub mod crypto;
pub mod layout;
pub mod models;
pub mod secret;

/// Crate identifier retained for workspace smoke checks.
pub const CRATE_NAME: &str = "ram-core";

pub use crypto::{KeyProtector, KeyProtectorError, ProtectorMode};
pub use layout::{Rect, compute_tile_rects};
pub use models::{
    AccountGroup, AccountId, AccountRecord, AppSettings, LaunchTarget, PresenceState, RecentPlace,
    Tag, ThemeId, TileLayout, VAULT_SCHEMA_VERSION, VaultPayload,
};
pub use secret::SecretString;
