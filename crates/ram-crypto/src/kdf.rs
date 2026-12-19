//! Argon2id key-derivation parameters and KEK derivation.

use argon2::{Algorithm, Argon2, Params, Version};
use ram_core::SecretString;
use zeroize::Zeroizing;

use crate::error::CryptoError;

/// Salt length in bytes for Argon2id password-mode vaults.
pub const SALT_LEN: usize = 16;

/// Minimum allowed Argon2id memory cost in KiB.
pub const MIN_MEMORY_KIB: u32 = 8;
/// Maximum allowed Argon2id memory cost in KiB (512 MiB cap prevents DoS from tampered headers).
pub const MAX_MEMORY_KIB: u32 = 524_288;
/// Minimum allowed Argon2id iteration count.
pub const MIN_ITERATIONS: u32 = 1;
/// Maximum allowed Argon2id iteration count.
pub const MAX_ITERATIONS: u32 = 64;
/// Minimum allowed Argon2id parallelism degree.
pub const MIN_PARALLELISM: u32 = 1;
/// Maximum allowed Argon2id parallelism degree.
pub const MAX_PARALLELISM: u32 = 16;

/// Parameters stored in the `RAMV1` header for password-mode key derivation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Params {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl Argon2Params {
    /// Zeroed sentinel stored in the header for DPAPI mode.
    pub const ZEROED: Self = Self {
        memory_kib: 0,
        iterations: 0,
        parallelism: 0,
    };

    /// Production defaults aligned with OWASP recommendations (64 MiB, 3 iterations, 1 lane).
    pub const fn recommended() -> Self {
        Self {
            memory_kib: 65_536,
            iterations: 3,
            parallelism: 1,
        }
    }

    /// Lightweight parameters strictly for fast unit tests.
    #[cfg(test)]
    pub const fn fast_for_tests() -> Self {
        Self {
            memory_kib: 8_192,
            iterations: 1,
            parallelism: 1,
        }
    }

    /// Validate that parameters are within safe, spec-compliant bounds.
    pub fn validate(self) -> Result<(), CryptoError> {
        if self.memory_kib < MIN_MEMORY_KIB || self.memory_kib > MAX_MEMORY_KIB {
            return Err(CryptoError::InvalidKdfParams("memory_kib out of bounds"));
        }
        if self.iterations < MIN_ITERATIONS || self.iterations > MAX_ITERATIONS {
            return Err(CryptoError::InvalidKdfParams("iterations out of bounds"));
        }
        if self.parallelism < MIN_PARALLELISM || self.parallelism > MAX_PARALLELISM {
            return Err(CryptoError::InvalidKdfParams("parallelism out of bounds"));
        }
        if self.memory_kib < self.parallelism.saturating_mul(8) {
            return Err(CryptoError::InvalidKdfParams(
                "memory_kib must be at least 8 * parallelism",
            ));
        }
        Ok(())
    }

    /// Returns `true` when all parameters are zero (canonical DPAPI header state).
    pub const fn is_zeroed(self) -> bool {
        self.memory_kib == 0 && self.iterations == 0 && self.parallelism == 0
    }
}

impl Default for Argon2Params {
    fn default() -> Self {
        Self::recommended()
    }
}

/// Derive a 32-byte key-encryption key (KEK) from `password` and `salt` using Argon2id v0x13.
pub fn derive_kek(
    password: &SecretString,
    salt: &[u8; SALT_LEN],
    params: Argon2Params,
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    if password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    params.validate()?;

    let argon_params = Params::new(
        params.memory_kib,
        params.iterations,
        params.parallelism,
        Some(32),
    )
    .map_err(|_| CryptoError::InvalidKdfParams("rejected by Argon2id"))?;

    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut kek = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(password.expose_secret().as_bytes(), salt, &mut *kek)
        .map_err(|_| CryptoError::InvalidKdfParams("Argon2id derivation failed"))?;
    Ok(kek)
}
