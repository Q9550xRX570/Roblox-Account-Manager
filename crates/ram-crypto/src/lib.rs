//! Pure-Rust envelope encryption (`XChaCha20-Poly1305` + optional `Argon2id` KEK + `zeroize`).

pub mod envelope;
pub mod error;
pub mod kdf;
pub mod store;

/// Crate identifier retained for workspace smoke checks.
pub const CRATE_NAME: &str = "ram-crypto";
/// Linked core crate identifier (keeps workspace dependency graph active).
pub const CORE_CRATE: &str = ram_core::CRATE_NAME;

pub use envelope::{
    DEK_HEADER_LEN, DEK_LEN, EnvelopeHeader, FORMAT_VERSION, MAGIC, NONCE_LEN, TAG_LEN,
    VaultEnvelope,
};
pub use error::CryptoError;
pub use kdf::{Argon2Params, SALT_LEN, derive_kek};
pub use store::{UnlockedVault, VaultStore, atomic_write};

#[cfg(test)]
mod tests;
