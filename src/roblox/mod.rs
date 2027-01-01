//! Talking to Roblox: web requests and starting the game client.

pub mod api;
pub mod launch;
pub mod servers;
pub mod share_link;

/// Digits only, not zero. What Roblox uses for places and users.
pub fn is_place_id(text: &str) -> bool {
    (1..=20).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text.bytes().any(|byte| byte != b'0')
}
