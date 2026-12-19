//! `RAMV1` binary envelope format using `XChaCha20-Poly1305` and envelope DEK wrapping.
//!
//! Layout (little-endian):
//! ```text
//! DEK header (64 bytes, authenticated as AAD when wrapping/unwrapping the DEK):
//!   [0..5]   magic:           b"RAMV1"
//!   [5..7]   version:         u16 LE (1)
//!   [7]      mode:            u8 (1 = Dpapi, 2 = Password)
//!   [8..24]  salt:            [u8; 16] (zeroed in Dpapi mode)
//!   [24..28] memory_kib:      u32 LE   (0 in Dpapi mode)
//!   [28..32] iterations:      u32 LE   (0 in Dpapi mode)
//!   [32..36] parallelism:     u32 LE   (0 in Dpapi mode)
//!   [36..60] dek_nonce:       [u8; 24] (zeroed in Dpapi mode)
//!   [60..64] wrapped_dek_len: u32 LE   (1..=MAX_WRAPPED_DEK_LEN)
//! Body:
//!   [64..88]                         payload_nonce: [u8; 24]
//!   [88..88+wrapped_dek_len]         wrapped_dek:   Vec<u8>
//!   [88+wrapped_dek_len..]           payload_ct:    Vec<u8> (>= 16 bytes tag)
//! ```
//!
//! AAD scoping:
//! - DEK wrap AAD is the exact 64-byte DEK header so modifying `mode`, `salt`, KDF params,
//!   `dek_nonce`, or `wrapped_dek_len` invalidates the wrapped DEK.
//! - Payload AEAD AAD is `b"RAMV1-PAYLOAD" || version_le || payload_nonce`, which binds the
//!   payload ciphertext to the format version and nonce while allowing password changes and
//!   DPAPI <-> Password mode switches to re-wrap the DEK **without re-encrypting `payload_ct`**.

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use ram_core::{KeyProtector, ProtectorMode, SecretString, VaultPayload};
use zeroize::Zeroizing;

use crate::error::CryptoError;
use crate::kdf::{Argon2Params, SALT_LEN, derive_kek};

/// Envelope format magic bytes.
pub const MAGIC: &[u8; 5] = b"RAMV1";
/// Supported envelope format version.
pub const FORMAT_VERSION: u16 = 1;
/// Byte length of an `XChaCha20-Poly1305` nonce.
pub const NONCE_LEN: usize = 24;
/// Byte length of a `Poly1305` authentication tag.
pub const TAG_LEN: usize = 16;
/// Byte length of a data-encryption key (DEK).
pub const DEK_LEN: usize = 32;
/// Fixed length of the authenticated DEK header prefix.
pub const DEK_HEADER_LEN: usize = 5 + 2 + 1 + SALT_LEN + 4 + 4 + 4 + NONCE_LEN + 4; // 64
/// Minimum total envelope size (header + payload nonce + 1-byte wrapped DEK + empty payload tag).
pub const MIN_ENVELOPE_LEN: usize = DEK_HEADER_LEN + NONCE_LEN + 1 + TAG_LEN;
/// Upper bound on wrapped DEK bytes to avoid unbounded allocations from corrupted headers.
pub const MAX_WRAPPED_DEK_LEN: usize = 4_096;
/// Upper bound on total vault file bytes (64 MiB).
pub const MAX_VAULT_BYTES: usize = 64 * 1024 * 1024;
/// Expected wrapped DEK length in Password mode (`32`-byte DEK + `16`-byte tag).
pub const PASSWORD_WRAPPED_DEK_LEN: usize = DEK_LEN + TAG_LEN;

const PAYLOAD_AAD_PREFIX: &[u8; 13] = b"RAMV1-PAYLOAD";
const PAYLOAD_AAD_LEN: usize = PAYLOAD_AAD_PREFIX.len() + 2 + NONCE_LEN;

/// Parsed, validated `RAMV1` DEK header (contains no secrets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvelopeHeader {
    pub version: u16,
    pub mode: ProtectorMode,
    pub salt: [u8; SALT_LEN],
    pub kdf_params: Argon2Params,
    pub dek_nonce: [u8; NONCE_LEN],
    pub wrapped_dek_len: usize,
}

impl EnvelopeHeader {
    /// Construct a canonical header for DPAPI mode.
    pub fn new_dpapi(wrapped_dek_len: usize) -> Result<Self, CryptoError> {
        if wrapped_dek_len == 0 || wrapped_dek_len > MAX_WRAPPED_DEK_LEN {
            return Err(CryptoError::InvalidHeader("wrapped_dek_len out of bounds"));
        }
        Ok(Self {
            version: FORMAT_VERSION,
            mode: ProtectorMode::Dpapi,
            salt: [0u8; SALT_LEN],
            kdf_params: Argon2Params::ZEROED,
            dek_nonce: [0u8; NONCE_LEN],
            wrapped_dek_len,
        })
    }

    /// Construct a canonical header for Password mode.
    pub fn new_password(
        salt: [u8; SALT_LEN],
        kdf_params: Argon2Params,
        dek_nonce: [u8; NONCE_LEN],
    ) -> Result<Self, CryptoError> {
        kdf_params.validate()?;
        Ok(Self {
            version: FORMAT_VERSION,
            mode: ProtectorMode::Password,
            salt,
            kdf_params,
            dek_nonce,
            wrapped_dek_len: PASSWORD_WRAPPED_DEK_LEN,
        })
    }

    /// Serialize the 64-byte header (used verbatim as the DEK wrap AAD).
    pub fn to_bytes(&self) -> [u8; DEK_HEADER_LEN] {
        let mut out = [0u8; DEK_HEADER_LEN];
        out[0..5].copy_from_slice(MAGIC);
        out[5..7].copy_from_slice(&self.version.to_le_bytes());
        out[7] = self.mode.as_u8();
        out[8..24].copy_from_slice(&self.salt);
        out[24..28].copy_from_slice(&self.kdf_params.memory_kib.to_le_bytes());
        out[28..32].copy_from_slice(&self.kdf_params.iterations.to_le_bytes());
        out[32..36].copy_from_slice(&self.kdf_params.parallelism.to_le_bytes());
        out[36..60].copy_from_slice(&self.dek_nonce);
        let len_u32 = u32::try_from(self.wrapped_dek_len).unwrap_or(u32::MAX);
        out[60..64].copy_from_slice(&len_u32.to_le_bytes());
        out
    }

    /// Parse and strictly validate the 64-byte header prefix from `raw`.
    pub fn parse(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() < DEK_HEADER_LEN {
            return Err(CryptoError::TruncatedEnvelope);
        }
        if &raw[0..5] != MAGIC {
            return Err(CryptoError::InvalidMagic);
        }
        let version = u16::from_le_bytes([raw[5], raw[6]]);
        if version != FORMAT_VERSION {
            return Err(CryptoError::UnsupportedVersion(version));
        }
        let mode = ProtectorMode::from_u8(raw[7]).ok_or(CryptoError::InvalidMode(raw[7]))?;

        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&raw[8..24]);

        let kdf_params = Argon2Params {
            memory_kib: u32::from_le_bytes([raw[24], raw[25], raw[26], raw[27]]),
            iterations: u32::from_le_bytes([raw[28], raw[29], raw[30], raw[31]]),
            parallelism: u32::from_le_bytes([raw[32], raw[33], raw[34], raw[35]]),
        };

        let mut dek_nonce = [0u8; NONCE_LEN];
        dek_nonce.copy_from_slice(&raw[36..60]);

        let wrapped_dek_len =
            u32::from_le_bytes([raw[60], raw[61], raw[62], raw[63]]) as usize;
        if wrapped_dek_len == 0 || wrapped_dek_len > MAX_WRAPPED_DEK_LEN {
            return Err(CryptoError::InvalidHeader("wrapped_dek_len out of bounds"));
        }

        match mode {
            ProtectorMode::Dpapi => {
                if salt != [0u8; SALT_LEN]
                    || !kdf_params.is_zeroed()
                    || dek_nonce != [0u8; NONCE_LEN]
                {
                    return Err(CryptoError::InvalidHeader(
                        "non-zero password fields in DPAPI header",
                    ));
                }
            }
            ProtectorMode::Password => {
                kdf_params.validate()?;
                if wrapped_dek_len != PASSWORD_WRAPPED_DEK_LEN {
                    return Err(CryptoError::InvalidHeader(
                        "unexpected wrapped_dek_len for password mode",
                    ));
                }
            }
        }

        Ok(Self {
            version,
            mode,
            salt,
            kdf_params,
            dek_nonce,
            wrapped_dek_len,
        })
    }
}

/// Complete decoded `RAMV1` envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultEnvelope {
    pub header: EnvelopeHeader,
    pub payload_nonce: [u8; NONCE_LEN],
    pub wrapped_dek: Vec<u8>,
    pub payload_ct: Vec<u8>,
}

impl VaultEnvelope {
    /// Seal a new `RAMV1` envelope using a fresh random DEK and a [`KeyProtector`].
    pub fn seal_new_with_protector(
        payload: &VaultPayload,
        protector: &dyn KeyProtector,
    ) -> Result<(Self, Zeroizing<[u8; DEK_LEN]>), CryptoError> {
        let dek = generate_dek()?;
        let (payload_nonce, payload_ct) = encrypt_payload(&dek, payload)?;
        let (header, wrapped_dek) = wrap_dek_with_protector(&dek, protector)?;
        Ok((
            Self {
                header,
                payload_nonce,
                wrapped_dek,
                payload_ct,
            },
            dek,
        ))
    }

    /// Seal a new `RAMV1` envelope using a fresh random DEK and an `Argon2id` master password.
    pub fn seal_new_with_password(
        payload: &VaultPayload,
        password: &SecretString,
        params: Argon2Params,
    ) -> Result<(Self, Zeroizing<[u8; DEK_LEN]>), CryptoError> {
        let dek = generate_dek()?;
        let (payload_nonce, payload_ct) = encrypt_payload(&dek, payload)?;
        let (header, wrapped_dek) = wrap_dek_with_password(&dek, password, params)?;
        Ok((
            Self {
                header,
                payload_nonce,
                wrapped_dek,
                payload_ct,
            },
            dek,
        ))
    }

    /// Encode this envelope into its canonical binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CryptoError> {
        if self.wrapped_dek.len() != self.header.wrapped_dek_len {
            return Err(CryptoError::InvalidHeader(
                "wrapped_dek length does not match header",
            ));
        }
        if self.payload_ct.len() < TAG_LEN {
            return Err(CryptoError::TruncatedEnvelope);
        }
        let total = DEK_HEADER_LEN
            .checked_add(NONCE_LEN)
            .and_then(|n| n.checked_add(self.wrapped_dek.len()))
            .and_then(|n| n.checked_add(self.payload_ct.len()))
            .ok_or(CryptoError::VaultTooLarge)?;
        if total > MAX_VAULT_BYTES {
            return Err(CryptoError::VaultTooLarge);
        }

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.header.to_bytes());
        out.extend_from_slice(&self.payload_nonce);
        out.extend_from_slice(&self.wrapped_dek);
        out.extend_from_slice(&self.payload_ct);
        Ok(out)
    }

    /// Parse and validate a binary `RAMV1` envelope.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() > MAX_VAULT_BYTES {
            return Err(CryptoError::VaultTooLarge);
        }
        if raw.len() < MIN_ENVELOPE_LEN {
            return Err(CryptoError::TruncatedEnvelope);
        }
        let header = EnvelopeHeader::parse(raw)?;
        let nonce_start = DEK_HEADER_LEN;
        let nonce_end = nonce_start + NONCE_LEN;
        let wrapped_end = nonce_end
            .checked_add(header.wrapped_dek_len)
            .ok_or(CryptoError::TruncatedEnvelope)?;
        if raw.len() < wrapped_end + TAG_LEN {
            return Err(CryptoError::TruncatedEnvelope);
        }

        let mut payload_nonce = [0u8; NONCE_LEN];
        payload_nonce.copy_from_slice(&raw[nonce_start..nonce_end]);
        let wrapped_dek = raw[nonce_end..wrapped_end].to_vec();
        let payload_ct = raw[wrapped_end..].to_vec();

        Ok(Self {
            header,
            payload_nonce,
            wrapped_dek,
            payload_ct,
        })
    }

    /// Unwrap the DEK using a [`KeyProtector`].
    pub fn unwrap_dek_with_protector(
        &self,
        protector: &dyn KeyProtector,
    ) -> Result<Zeroizing<[u8; DEK_LEN]>, CryptoError> {
        if self.header.mode != protector.mode_id() {
            return Err(CryptoError::ModeMismatch {
                expected: protector.mode_id(),
                actual: self.header.mode,
            });
        }
        let aad = self.header.to_bytes();
        let dek = protector.unwrap_dek(&self.wrapped_dek, &aad)?;
        Ok(dek)
    }

    /// Unwrap the DEK using an `Argon2id` master password.
    pub fn unwrap_dek_with_password(
        &self,
        password: &SecretString,
    ) -> Result<Zeroizing<[u8; DEK_LEN]>, CryptoError> {
        if self.header.mode != ProtectorMode::Password {
            return Err(CryptoError::ModeMismatch {
                expected: ProtectorMode::Password,
                actual: self.header.mode,
            });
        }
        let kek = derive_kek(password, &self.header.salt, self.header.kdf_params)?;
        let cipher = XChaCha20Poly1305::new((&*kek).into());
        let nonce = XNonce::from(self.header.dek_nonce);
        let aad = self.header.to_bytes();
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &self.wrapped_dek,
                        aad: &aad,
                    },
                )
                .map_err(|_| CryptoError::DecryptionFailed)?,
        );
        if plaintext.len() != DEK_LEN {
            return Err(CryptoError::DecryptionFailed);
        }
        let mut dek = Zeroizing::new([0u8; DEK_LEN]);
        dek.copy_from_slice(&plaintext);
        Ok(dek)
    }

    /// Decrypt and deserialize the vault payload using an unlocked DEK.
    pub fn decrypt_payload(&self, dek: &[u8; DEK_LEN]) -> Result<VaultPayload, CryptoError> {
        let cipher = XChaCha20Poly1305::new(dek.into());
        let nonce = XNonce::from(self.payload_nonce);
        let aad = build_payload_aad(self.header.version, &self.payload_nonce);
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &self.payload_ct,
                        aad: &aad,
                    },
                )
                .map_err(|_| CryptoError::DecryptionFailed)?,
        );
        serde_json::from_slice(&plaintext).map_err(|e| CryptoError::from_serde(&e))
    }

    /// Replace the encrypted payload using a **fresh random `payload_nonce`** and existing DEK.
    pub fn update_payload(
        &mut self,
        dek: &[u8; DEK_LEN],
        payload: &VaultPayload,
    ) -> Result<(), CryptoError> {
        let (nonce, ct) = encrypt_payload(dek, payload)?;
        self.payload_nonce = nonce;
        self.payload_ct = ct;
        Ok(())
    }

    /// Re-wrap the existing DEK under a new master password **without re-encrypting `payload_ct`**.
    pub fn rewrap_with_password(
        &mut self,
        dek: &[u8; DEK_LEN],
        new_password: &SecretString,
        params: Argon2Params,
    ) -> Result<(), CryptoError> {
        let (header, wrapped_dek) = wrap_dek_with_password(dek, new_password, params)?;
        self.header = header;
        self.wrapped_dek = wrapped_dek;
        Ok(())
    }

    /// Re-wrap the existing DEK under a [`KeyProtector`] **without re-encrypting `payload_ct`**.
    pub fn rewrap_with_protector(
        &mut self,
        dek: &[u8; DEK_LEN],
        protector: &dyn KeyProtector,
    ) -> Result<(), CryptoError> {
        let (header, wrapped_dek) = wrap_dek_with_protector(dek, protector)?;
        self.header = header;
        self.wrapped_dek = wrapped_dek;
        Ok(())
    }
}

/// Fill a fixed-size buffer using the OS CSPRNG.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|_| CryptoError::RngFailed)?;
    Ok(buf)
}

pub(crate) fn generate_dek() -> Result<Zeroizing<[u8; DEK_LEN]>, CryptoError> {
    Ok(Zeroizing::new(random_bytes::<DEK_LEN>()?))
}

fn build_payload_aad(version: u16, payload_nonce: &[u8; NONCE_LEN]) -> [u8; PAYLOAD_AAD_LEN] {
    let mut aad = [0u8; PAYLOAD_AAD_LEN];
    aad[0..13].copy_from_slice(PAYLOAD_AAD_PREFIX);
    aad[13..15].copy_from_slice(&version.to_le_bytes());
    aad[15..39].copy_from_slice(payload_nonce);
    aad
}

fn encrypt_payload(
    dek: &[u8; DEK_LEN],
    payload: &VaultPayload,
) -> Result<([u8; NONCE_LEN], Vec<u8>), CryptoError> {
    let plaintext =
        Zeroizing::new(serde_json::to_vec(payload).map_err(|e| CryptoError::from_serde(&e))?);
    let nonce_bytes = random_bytes::<NONCE_LEN>()?;
    let cipher = XChaCha20Poly1305::new(dek.into());
    let nonce = XNonce::from(nonce_bytes);
    let aad = build_payload_aad(FORMAT_VERSION, &nonce_bytes);
    let ct = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::DecryptionFailed)?;
    Ok((nonce_bytes, ct))
}

fn wrap_dek_with_password(
    dek: &[u8; DEK_LEN],
    password: &SecretString,
    params: Argon2Params,
) -> Result<(EnvelopeHeader, Vec<u8>), CryptoError> {
    if password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    params.validate()?;
    let salt = random_bytes::<SALT_LEN>()?;
    let dek_nonce_bytes = random_bytes::<NONCE_LEN>()?;
    let header = EnvelopeHeader::new_password(salt, params, dek_nonce_bytes)?;
    let aad = header.to_bytes();

    let kek = derive_kek(password, &salt, params)?;
    let cipher = XChaCha20Poly1305::new((&*kek).into());
    let nonce = XNonce::from(dek_nonce_bytes);
    let wrapped = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: dek,
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::DecryptionFailed)?;
    debug_assert_eq!(wrapped.len(), PASSWORD_WRAPPED_DEK_LEN);
    Ok((header, wrapped))
}

fn wrap_dek_with_protector(
    dek: &[u8; DEK_LEN],
    protector: &dyn KeyProtector,
) -> Result<(EnvelopeHeader, Vec<u8>), CryptoError> {
    if protector.mode_id() != ProtectorMode::Dpapi {
        return Err(CryptoError::InvalidHeader(
            "KeyProtector wrap requires DPAPI mode",
        ));
    }
    // Wrapped DEK length must be encoded inside the header AAD *before* sealing.
    // Call `wrap_dek` once with a canonical placeholder header to discover its exact output size,
    // wait: DPAPI ciphertext length depends only on plaintext length, so we probe-free check if
    // the protector produces a deterministic length by checking first or supporting a canonical
    // two-pass: wait — for a custom protector whose wrapped length depends on `aad` or is fixed,
    // compute with exact length. We reject mismatched length!
    let placeholder = EnvelopeHeader::new_dpapi(PASSWORD_WRAPPED_DEK_LEN)?;
    let probe = protector.wrap_dek(dek, &placeholder.to_bytes())?;
    let header = EnvelopeHeader::new_dpapi(probe.len())?;
    if probe.len() == PASSWORD_WRAPPED_DEK_LEN {
        return Ok((header, probe));
    }
    let wrapped = protector.wrap_dek(dek, &header.to_bytes())?;
    if wrapped.len() != header.wrapped_dek_len {
        return Err(CryptoError::InvalidHeader(
            "key protector returned inconsistent wrapped DEK length",
        ));
    }
    Ok((header, wrapped))
}
