//! Pure-Rust async Roblox API client (`reqwest` + `rustls-tls`) and launch URI builder.

/// Placeholder crate marker until Milestone 2 API client lands.
pub const CRATE_NAME: &str = "ram-roblox";
/// Linked core crate identifier (keeps workspace dependency graph active).
pub const CORE_CRATE: &str = ram_core::CRATE_NAME;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke() {
        assert_eq!(CRATE_NAME, "ram-roblox");
        assert_eq!(ram_core::CRATE_NAME, "ram-core");
    }
}
