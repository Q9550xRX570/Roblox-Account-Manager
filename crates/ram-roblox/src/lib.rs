//! Pure-Rust async Roblox API client (`reqwest` + `rustls-tls`) and launch URI builder.

pub mod client;
pub mod error;
pub mod launch;
pub mod models;

/// Crate identifier retained for workspace smoke checks.
pub const CRATE_NAME: &str = "ram-roblox";

pub use client::RobloxClient;
pub use error::RobloxError;
pub use launch::{build_launch_uri, build_launch_uri_at, parse_private_server_link};
pub use models::{
    AuthenticatedUser, AvatarHeadshot, ClientConfig, HeadshotSize, PlaceDetails, PublicServer,
    RobloxEndpoints, UserPresence,
};
