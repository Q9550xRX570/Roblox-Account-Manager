//! Redacted error types for `ram-crypto`.

use ram_core::{KeyProtectorError, ProtectorMode};
use thiserror::Error;

/// Error returned by envelope encryption, key derivation, and vault storage operations.
///
/// None of these variants carry raw keys, passwords, cookies, or decrypted payload text.
#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid vault magic header")]
    InvalidMagic,
    #[error("unsupported vault format version: {0}")]
    UnsupportedVersion(u16),
    #[error("invalid key protector mode byte: {0}")]
    InvalidMode(u8),
    #[error("vault envelope is truncated")]
    TruncatedEnvelope,
    #[error("invalid vault header: {0}")]
    InvalidHeader(&'static str),
    #[error("invalid Argon2id parameters: {0}")]
    InvalidKdfParams(&'static str),
    #[error("vault size exceeds safety limit")]
    VaultTooLarge,
    #[error("protector mode mismatch: expected {expected:?}, found {actual:?}")]
    ModeMismatch {
        expected: ProtectorMode,
        actual: ProtectorMode,
    },
    #[error("password must not be empty")]
    EmptyPassword,
    #[error("authentication or decryption failed")]
    DecryptionFailed,
    #[error("operating system CSPRNG failed")]
    RngFailed,
    #[error("key protector error: {0}")]
    KeyProtector(#[from] KeyProtectorError),
    #[error("payload serialization failed ({kind} at line {line}, column {column})")]
    Serialization {
        kind: &'static str,
        line: usize,
        column: usize,
    },
    #[error("vault I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl CryptoError {
    /// Convert a `serde_json::Error` without retaining any message text that could echo input.
    pub(crate) fn from_serde(err: &serde_json::Error) -> Self {
        let kind = match err.classify() {
            serde_json::error::Category::Io => "io",
            serde_json::error::Category::Syntax => "syntax",
            serde_json::error::Category::Data => "data",
            serde_json::error::Category::Eof => "eof",
        };
        Self::Serialization {
            kind,
            line: err.line(),
            column: err.column(),
        }
    }
}
