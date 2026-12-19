//! Atomic vault file storage, mode migration, password rotation, and portable backups.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use ram_core::{KeyProtector, ProtectorMode, SecretString, VaultPayload};
use zeroize::Zeroizing;

use crate::envelope::{DEK_LEN, EnvelopeHeader, MAX_VAULT_BYTES, VaultEnvelope, random_bytes};
use crate::error::CryptoError;
use crate::kdf::Argon2Params;

/// File-backed `RAMV1` vault manager using atomic write-sync-rename persistence.
#[derive(Debug, Clone)]
pub struct VaultStore {
    path: PathBuf,
}

impl VaultStore {
    /// Create a vault store handle pointing to `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Return the configured vault file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `true` if the vault file exists on disk.
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// Read and validate only the envelope header without decrypting or deriving a KEK.
    pub fn inspect_header(&self) -> Result<EnvelopeHeader, CryptoError> {
        let bytes = read_bounded(&self.path)?;
        EnvelopeHeader::parse(&bytes)
    }

    /// Create a new vault protected by a platform [`KeyProtector`] (e.g. Windows DPAPI).
    pub fn create_with_protector(
        &self,
        payload: &VaultPayload,
        protector: &dyn KeyProtector,
    ) -> Result<UnlockedVault, CryptoError> {
        let (envelope, dek) = VaultEnvelope::seal_new_with_protector(payload, protector)?;
        let bytes = envelope.to_bytes()?;
        atomic_write(&self.path, &bytes)?;
        Ok(UnlockedVault {
            path: self.path.clone(),
            envelope,
            dek,
        })
    }

    /// Create a new vault protected by an `Argon2id` master password using recommended parameters.
    pub fn create_with_password(
        &self,
        payload: &VaultPayload,
        password: &SecretString,
    ) -> Result<UnlockedVault, CryptoError> {
        self.create_with_password_params(payload, password, Argon2Params::recommended())
    }

    /// Create a new vault protected by an `Argon2id` master password with explicit KDF parameters.
    pub fn create_with_password_params(
        &self,
        payload: &VaultPayload,
        password: &SecretString,
        params: Argon2Params,
    ) -> Result<UnlockedVault, CryptoError> {
        let (envelope, dek) = VaultEnvelope::seal_new_with_password(payload, password, params)?;
        let bytes = envelope.to_bytes()?;
        atomic_write(&self.path, &bytes)?;
        Ok(UnlockedVault {
            path: self.path.clone(),
            envelope,
            dek,
        })
    }

    /// Unlock an existing vault using a platform [`KeyProtector`].
    pub fn unlock_with_protector(
        &self,
        protector: &dyn KeyProtector,
    ) -> Result<(UnlockedVault, VaultPayload), CryptoError> {
        let raw = read_bounded(&self.path)?;
        let envelope = VaultEnvelope::from_bytes(&raw)?;
        let dek = envelope.unwrap_dek_with_protector(protector)?;
        let payload = envelope.decrypt_payload(&dek)?;
        Ok((
            UnlockedVault {
                path: self.path.clone(),
                envelope,
                dek,
            },
            payload,
        ))
    }

    /// Unlock an existing vault using an `Argon2id` master password.
    pub fn unlock_with_password(
        &self,
        password: &SecretString,
    ) -> Result<(UnlockedVault, VaultPayload), CryptoError> {
        let raw = read_bounded(&self.path)?;
        let envelope = VaultEnvelope::from_bytes(&raw)?;
        let dek = envelope.unwrap_dek_with_password(password)?;
        let payload = envelope.decrypt_payload(&dek)?;
        Ok((
            UnlockedVault {
                path: self.path.clone(),
                envelope,
                dek,
            },
            payload,
        ))
    }

    /// Change a password-mode vault's master password by verifying `old_password` and re-wrapping
    /// the DEK **without re-encrypting the vault payload**.
    pub fn change_password(
        &self,
        old_password: &SecretString,
        new_password: &SecretString,
    ) -> Result<(), CryptoError> {
        self.change_password_with_params(old_password, new_password, Argon2Params::recommended())
    }

    /// Same as [`Self::change_password`] with explicit Argon2id parameters for the new wrap.
    pub fn change_password_with_params(
        &self,
        old_password: &SecretString,
        new_password: &SecretString,
        params: Argon2Params,
    ) -> Result<(), CryptoError> {
        let raw = read_bounded(&self.path)?;
        let mut envelope = VaultEnvelope::from_bytes(&raw)?;
        let dek = envelope.unwrap_dek_with_password(old_password)?;
        envelope.rewrap_with_password(&dek, new_password, params)?;
        let bytes = envelope.to_bytes()?;
        atomic_write(&self.path, &bytes)
    }

    /// Export a portable, password-encrypted `RAMV1` backup using a **fresh random DEK**.
    pub fn export_backup_bytes(
        payload: &VaultPayload,
        backup_password: &SecretString,
    ) -> Result<Vec<u8>, CryptoError> {
        Self::export_backup_bytes_with_params(payload, backup_password, Argon2Params::recommended())
    }

    /// Same as [`Self::export_backup_bytes`] with explicit Argon2id parameters.
    pub fn export_backup_bytes_with_params(
        payload: &VaultPayload,
        backup_password: &SecretString,
        params: Argon2Params,
    ) -> Result<Vec<u8>, CryptoError> {
        let (envelope, _backup_dek) =
            VaultEnvelope::seal_new_with_password(payload, backup_password, params)?;
        envelope.to_bytes()
    }

    /// Export a portable, password-encrypted `RAMV1` backup file atomically.
    pub fn export_backup(
        backup_path: &Path,
        payload: &VaultPayload,
        backup_password: &SecretString,
    ) -> Result<(), CryptoError> {
        let bytes = Self::export_backup_bytes(payload, backup_password)?;
        atomic_write(backup_path, &bytes)
    }

    /// Decrypt and validate a portable password-encrypted `RAMV1` backup from raw bytes.
    pub fn import_backup_bytes(
        raw: &[u8],
        backup_password: &SecretString,
    ) -> Result<VaultPayload, CryptoError> {
        let envelope = VaultEnvelope::from_bytes(raw)?;
        let dek = envelope.unwrap_dek_with_password(backup_password)?;
        envelope.decrypt_payload(&dek)
    }

    /// Read, decrypt, and validate a portable password-encrypted `RAMV1` backup file.
    pub fn import_backup(
        backup_path: &Path,
        backup_password: &SecretString,
    ) -> Result<VaultPayload, CryptoError> {
        let raw = read_bounded(backup_path)?;
        Self::import_backup_bytes(&raw, backup_password)
    }
}

/// Handle to an unlocked vault holding the 32-byte DEK in a zeroizing buffer (never KEK).
pub struct UnlockedVault {
    path: PathBuf,
    envelope: VaultEnvelope,
    dek: Zeroizing<[u8; DEK_LEN]>,
}

impl fmt::Debug for UnlockedVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedVault")
            .field("path", &self.path)
            .field("mode", &self.envelope.header.mode)
            .field("dek", &"[REDACTED]")
            .finish()
    }
}

impl UnlockedVault {
    /// Current DEK protection mode of this vault.
    pub fn mode(&self) -> ProtectorMode {
        self.envelope.header.mode
    }

    /// Path to the vault file on disk.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Encrypt `payload` under a fresh random nonce and write atomically to disk.
    pub fn save(&mut self, payload: &VaultPayload) -> Result<(), CryptoError> {
        self.envelope.update_payload(&self.dek, payload)?;
        let bytes = self.envelope.to_bytes()?;
        atomic_write(&self.path, &bytes)
    }

    /// Re-wrap the vault DEK under a new master password (or migrate DPAPI -> Password)
    /// **without re-encrypting the payload ciphertext**.
    pub fn rewrap_with_password(&mut self, new_password: &SecretString) -> Result<(), CryptoError> {
        self.rewrap_with_password_params(new_password, Argon2Params::recommended())
    }

    /// Same as [`Self::rewrap_with_password`] with explicit Argon2id parameters.
    pub fn rewrap_with_password_params(
        &mut self,
        new_password: &SecretString,
        params: Argon2Params,
    ) -> Result<(), CryptoError> {
        self.envelope
            .rewrap_with_password(&self.dek, new_password, params)?;
        let bytes = self.envelope.to_bytes()?;
        atomic_write(&self.path, &bytes)
    }

    /// Re-wrap the vault DEK under a platform [`KeyProtector`] (e.g. migrate Password -> DPAPI)
    /// **without re-encrypting the payload ciphertext**.
    pub fn rewrap_with_protector(
        &mut self,
        protector: &dyn KeyProtector,
    ) -> Result<(), CryptoError> {
        self.envelope.rewrap_with_protector(&self.dek, protector)?;
        let bytes = self.envelope.to_bytes()?;
        atomic_write(&self.path, &bytes)
    }

    /// Export the current persisted vault contents as a portable password-encrypted backup
    /// using a fresh independent backup DEK.
    pub fn export_backup(
        &self,
        backup_path: &Path,
        backup_password: &SecretString,
    ) -> Result<(), CryptoError> {
        let payload = self.envelope.decrypt_payload(&self.dek)?;
        VaultStore::export_backup(backup_path, &payload, backup_password)
    }

    /// Lock the vault immediately, dropping and zeroizing the in-memory DEK.
    pub fn lock(self) {
        drop(self);
    }
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, CryptoError> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_VAULT_BYTES as u64 {
        return Err(CryptoError::VaultTooLarge);
    }
    Ok(fs::read(path)?)
}

/// Write `bytes` atomically via sibling temp file -> `sync_all` -> `rename`.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CryptoError> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let suffix = random_bytes::<8>()?;
    let mut hex = String::with_capacity(16);
    for b in suffix {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("vault");
    let tmp_path = parent.join(format!(".{file_name}.{}.{hex}.tmp", std::process::id()));

    let write_res = (|| -> Result<(), CryptoError> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)?;
        #[cfg(unix)]
        {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}
