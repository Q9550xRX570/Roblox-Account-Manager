//! Key-wrapping abstraction shared between `ram-crypto` and platform protectors (`ram-win32`).

use thiserror::Error;
use zeroize::Zeroizing;

/// Vault DEK protection mode encoded in the `RAMV1` envelope header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ProtectorMode {
    /// Windows DPAPI per-user protection (`ram-win32`).
    Dpapi = 1,
    /// Portable `Argon2id` + `XChaCha20-Poly1305` master-password protection (`ram-crypto`).
    Password = 2,
}

impl ProtectorMode {
    /// Raw byte identifier written into the envelope header.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Decode a mode byte from an envelope header.
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Dpapi),
            2 => Some(Self::Password),
            _ => None,
        }
    }
}

/// Redacted error returned by [`KeyProtector`] implementations.
///
/// Implementations must never include raw key bytes, passwords, or decrypted data in error messages.
#[derive(Debug, Error)]
pub enum KeyProtectorError {
    #[error("key protector operation failed: {0}")]
    Failed(String),
    #[error("key protector mode is unavailable on this platform")]
    Unavailable,
}

/// Wraps and unwraps a 32-byte data-encryption key (DEK), binding it to envelope `aad` bytes.
pub trait KeyProtector: Send + Sync {
    /// Protector mode identifier stored in the vault envelope header.
    fn mode_id(&self) -> ProtectorMode;

    /// Protect a 32-byte DEK using `aad` (header bytes) as associated data / entropy.
    fn wrap_dek(&self, dek: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, KeyProtectorError>;

    /// Recover a 32-byte DEK from `wrapped`, verifying `aad` matches what was used during wrapping.
    fn unwrap_dek(
        &self,
        wrapped: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, KeyProtectorError>;
}
