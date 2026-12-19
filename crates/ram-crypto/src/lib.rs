//! Pure-Rust envelope encryption (`XChaCha20-Poly1305` + optional `Argon2id` KEK + `zeroize`).

/// Placeholder crate marker until Milestone 1 vault implementation lands.
pub const CRATE_NAME: &str = "ram-crypto";
/// Linked core crate identifier (keeps workspace dependency graph active).
pub const CORE_CRATE: &str = ram_core::CRATE_NAME;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke() {
        assert_eq!(CRATE_NAME, "ram-crypto");
        assert_eq!(ram_core::CRATE_NAME, "ram-core");
    }
}
