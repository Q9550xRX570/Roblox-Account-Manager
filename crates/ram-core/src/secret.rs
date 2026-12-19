//! Redacted, zeroizing secret wrapper types.

use std::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

/// A UTF-8 secret string that zeroizes its buffer on drop and always redacts
/// its contents in [`fmt::Debug`] and [`fmt::Display`] output.
///
/// Intentionally does **not** implement `serde::Serialize` or `PartialEq` directly
/// to prevent accidental secret leakage into logs, plaintext configs, or error messages.
/// Use [`serde_secret`] explicitly on fields that are serialized solely into an encrypted vault.
#[derive(Clone, Default, Zeroize, ZeroizeOnDrop)]
pub struct SecretString(String);

impl SecretString {
    /// Wrap an owned `String` without copying it.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// Borrow the underlying secret string slice.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// Byte length of the wrapped secret.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if the wrapped secret is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Overwrite and clear the inner buffer immediately.
    pub fn clear(&mut self) {
        self.0.zeroize();
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self::new(value.to_owned())
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Explicit opt-in serde adapter for [`SecretString`] fields stored inside an encrypted vault payload.
pub mod serde_secret {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::SecretString;

    /// Serialize the raw secret value. Only use inside encrypted envelope payloads.
    pub fn serialize<S>(secret: &SecretString, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(secret.expose_secret())
    }

    /// Deserialize an owned string directly into a [`SecretString`].
    pub fn deserialize<'de, D>(deserializer: D) -> Result<SecretString, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(SecretString::new(raw))
    }
}
