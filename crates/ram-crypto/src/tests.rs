//! Unit tests for `RAMV1` envelope crypto, tamper resistance, mode migration, and backups.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use ram_core::{
    AccountGroup, AccountId, AccountRecord, KeyProtector, KeyProtectorError, PresenceState,
    ProtectorMode, SecretString, Tag, ThemeId, VAULT_SCHEMA_VERSION, VaultPayload,
};
use zeroize::Zeroizing;

use crate::envelope::{DEK_HEADER_LEN, DEK_LEN, MAGIC, NONCE_LEN, VaultEnvelope};
use crate::error::CryptoError;
use crate::kdf::Argon2Params;
use crate::store::VaultStore;

const TEST_COOKIE: &str = "_|WARNING:-DO-NOT-SHARE-THIS.--FAKE-COOKIE-FOR-TESTS-ONLY";
const TEST_PW: &str = "correct-horse-battery-staple";
const NEW_PW: &str = "another-strong-passphrase-2026";

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_vault_path(name: &str) -> (PathBuf, PathBuf) {
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "ram_crypto_test_{}_{}_{}",
        std::process::id(),
        id,
        name
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("vault.ramv1");
    (dir, path)
}

fn sample_payload() -> VaultPayload {
    VaultPayload {
        schema_version: VAULT_SCHEMA_VERSION,
        accounts: vec![AccountRecord {
            id: AccountId::new("acct-001"),
            user_id: 123_456,
            username: "builder_test".to_owned(),
            display_name: Some("Builder".to_owned()),
            alias: Some("Alt 1".to_owned()),
            notes: "mock note".to_owned(),
            group_id: Some("g1".to_owned()),
            tags: vec![Tag::new("test").unwrap()],
            cookie: SecretString::from(TEST_COOKIE),
            presence: PresenceState::Online,
            created_at_unix: 1_700_000_000,
            updated_at_unix: 1_700_000_001,
            last_launched_unix: None,
        }],
        groups: vec![AccountGroup {
            id: "g1".to_owned(),
            name: "Group 1".to_owned(),
            color_hex: None,
        }],
        settings: ram_core::AppSettings {
            theme: ThemeId::DarkSlate,
            ..Default::default()
        },
    }
}

/// Deterministic mock DPAPI protector binding `aad` via XChaCha20-Poly1305 with a variable-length
/// header tag to also exercise non-48-byte DPAPI wrapped DEKs.
struct MockDpapiProtector {
    key: [u8; 32],
    extra_pad: usize,
}

impl MockDpapiProtector {
    fn new(seed: u8, extra_pad: usize) -> Self {
        Self {
            key: [seed; 32],
            extra_pad,
        }
    }
}

impl KeyProtector for MockDpapiProtector {
    fn mode_id(&self) -> ProtectorMode {
        ProtectorMode::Dpapi
    }

    fn wrap_dek(&self, dek: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, KeyProtectorError> {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let nonce = XNonce::from([0x42u8; NONCE_LEN]);
        let mut msg = Vec::with_capacity(DEK_LEN + self.extra_pad);
        msg.extend_from_slice(dek);
        msg.resize(DEK_LEN + self.extra_pad, 0xA5);
        cipher
            .encrypt(&nonce, Payload { msg: &msg, aad })
            .map_err(|_| KeyProtectorError::Failed("mock wrap failed".to_owned()))
    }

    fn unwrap_dek(
        &self,
        wrapped: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, KeyProtectorError> {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let nonce = XNonce::from([0x42u8; NONCE_LEN]);
        let plain = Zeroizing::new(
            cipher
                .decrypt(&nonce, Payload { msg: wrapped, aad })
                .map_err(|_| KeyProtectorError::Failed("mock unwrap failed".to_owned()))?,
        );
        if plain.len() != DEK_LEN + self.extra_pad {
            return Err(KeyProtectorError::Failed("unexpected length".to_owned()));
        }
        let mut dek = Zeroizing::new([0u8; 32]);
        dek.copy_from_slice(&plain[..DEK_LEN]);
        Ok(dek)
    }
}

#[test]
fn password_vault_roundtrip_and_no_plaintext_leak() {
    let (dir, path) = temp_vault_path("pw_roundtrip");
    let store = VaultStore::new(&path);
    let payload = sample_payload();
    let pw = SecretString::from(TEST_PW);
    let params = Argon2Params::fast_for_tests();

    let unlocked = store
        .create_with_password_params(&payload, &pw, params)
        .expect("create vault");
    assert_eq!(unlocked.mode(), ProtectorMode::Password);
    assert!(!format!("{unlocked:?}").contains(TEST_COOKIE));
    assert!(format!("{unlocked:?}").contains("[REDACTED]"));
    unlocked.lock();

    let raw = std::fs::read(&path).expect("read vault file");
    assert_eq!(&raw[0..5], MAGIC);
    assert!(
        !raw.windows(TEST_COOKIE.len())
            .any(|w| w == TEST_COOKIE.as_bytes()),
        "cookie plaintext leaked into vault file"
    );
    assert!(
        !raw.windows(b"builder_test".len())
            .any(|w| w == b"builder_test"),
        "username plaintext leaked into vault file"
    );

    let header = store.inspect_header().expect("inspect header");
    assert_eq!(header.mode, ProtectorMode::Password);
    assert_eq!(header.kdf_params, params);

    let (unlocked, loaded) = store.unlock_with_password(&pw).expect("unlock");
    assert_eq!(loaded.accounts.len(), 1);
    assert_eq!(loaded.accounts[0].cookie.expose_secret(), TEST_COOKIE);
    assert_eq!(loaded.accounts[0].username, "builder_test");
    unlocked.lock();

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn wrong_password_and_empty_password_rejected() {
    let (dir, path) = temp_vault_path("wrong_pw");
    let store = VaultStore::new(&path);
    let payload = sample_payload();
    let pw = SecretString::from(TEST_PW);
    let wrong = SecretString::from("wrong-password");
    let empty = SecretString::from("");
    let params = Argon2Params::fast_for_tests();

    assert!(matches!(
        store.create_with_password_params(&payload, &empty, params),
        Err(CryptoError::EmptyPassword)
    ));

    store
        .create_with_password_params(&payload, &pw, params)
        .unwrap()
        .lock();

    assert!(matches!(
        store.unlock_with_password(&wrong),
        Err(CryptoError::DecryptionFailed)
    ));
    assert!(matches!(
        store.unlock_with_password(&empty),
        Err(CryptoError::EmptyPassword)
    ));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tampered_header_aad_nonce_and_ciphertext_all_fail() {
    let payload = sample_payload();
    let pw = SecretString::from(TEST_PW);
    let params = Argon2Params::fast_for_tests();

    let (env, _dek) = VaultEnvelope::seal_new_with_password(&payload, &pw, params).unwrap();
    let valid_bytes = env.to_bytes().unwrap();

    // Flip magic byte.
    let mut b = valid_bytes.clone();
    b[0] ^= 0x01;
    assert!(matches!(
        VaultEnvelope::from_bytes(&b),
        Err(CryptoError::InvalidMagic)
    ));

    // Flip version byte.
    let mut b = valid_bytes.clone();
    b[5] ^= 0x01;
    assert!(matches!(
        VaultEnvelope::from_bytes(&b),
        Err(CryptoError::UnsupportedVersion(_))
    ));

    // Flip mode byte (downgrade attempt Password -> Dpapi).
    let mut b = valid_bytes.clone();
    b[7] = ProtectorMode::Dpapi.as_u8();
    assert!(matches!(
        VaultEnvelope::from_bytes(&b),
        Err(CryptoError::InvalidHeader(_))
    ));

    // Flip salt byte -> KDF + DEK AAD mismatch.
    let mut b = valid_bytes.clone();
    b[10] ^= 0x80;
    let e = VaultEnvelope::from_bytes(&b).unwrap();
    assert!(matches!(
        e.unwrap_dek_with_password(&pw),
        Err(CryptoError::DecryptionFailed)
    ));

    // Flip Argon2 iterations within valid range -> KDF + DEK AAD mismatch.
    let mut b = valid_bytes.clone();
    b[28] = (params.iterations + 1) as u8;
    let e = VaultEnvelope::from_bytes(&b).unwrap();
    assert!(matches!(
        e.unwrap_dek_with_password(&pw),
        Err(CryptoError::DecryptionFailed)
    ));

    // Flip DEK nonce byte.
    let mut b = valid_bytes.clone();
    b[40] ^= 0x04;
    let e = VaultEnvelope::from_bytes(&b).unwrap();
    assert!(matches!(
        e.unwrap_dek_with_password(&pw),
        Err(CryptoError::DecryptionFailed)
    ));

    // Flip payload nonce byte -> payload AEAD fails.
    let mut b = valid_bytes.clone();
    b[DEK_HEADER_LEN + 3] ^= 0x08;
    let e = VaultEnvelope::from_bytes(&b).unwrap();
    let dek = e.unwrap_dek_with_password(&pw).unwrap();
    assert!(matches!(
        e.decrypt_payload(&dek),
        Err(CryptoError::DecryptionFailed)
    ));

    // Flip wrapped DEK byte.
    let mut b = valid_bytes.clone();
    b[DEK_HEADER_LEN + NONCE_LEN + 2] ^= 0x20;
    let e = VaultEnvelope::from_bytes(&b).unwrap();
    assert!(matches!(
        e.unwrap_dek_with_password(&pw),
        Err(CryptoError::DecryptionFailed)
    ));

    // Flip payload ciphertext byte (last byte = Poly1305 tag).
    let mut b = valid_bytes.clone();
    let last = b.len() - 1;
    b[last] ^= 0x01;
    let e = VaultEnvelope::from_bytes(&b).unwrap();
    let dek = e.unwrap_dek_with_password(&pw).unwrap();
    assert!(matches!(
        e.decrypt_payload(&dek),
        Err(CryptoError::DecryptionFailed)
    ));

    // Truncated envelope.
    assert!(matches!(
        VaultEnvelope::from_bytes(&valid_bytes[..32]),
        Err(CryptoError::TruncatedEnvelope)
    ));
}

#[test]
fn password_change_rewraps_without_reencrypting_payload() {
    let (dir, path) = temp_vault_path("pw_rewrap");
    let store = VaultStore::new(&path);
    let payload = sample_payload();
    let old_pw = SecretString::from(TEST_PW);
    let new_pw = SecretString::from(NEW_PW);
    let params = Argon2Params::fast_for_tests();

    store
        .create_with_password_params(&payload, &old_pw, params)
        .unwrap()
        .lock();
    let before = VaultEnvelope::from_bytes(&std::fs::read(&path).unwrap()).unwrap();

    // Wrong old password must fail and leave vault unchanged.
    assert!(matches!(
        store.change_password_with_params(&SecretString::from("nope"), &new_pw, params),
        Err(CryptoError::DecryptionFailed)
    ));

    store
        .change_password_with_params(&old_pw, &new_pw, params)
        .expect("change password");
    let after = VaultEnvelope::from_bytes(&std::fs::read(&path).unwrap()).unwrap();

    // Payload nonce and ciphertext MUST be byte-for-byte identical.
    assert_eq!(before.payload_nonce, after.payload_nonce);
    assert_eq!(before.payload_ct, after.payload_ct);
    // Wrapped DEK and salt/nonce must rotate.
    assert_ne!(before.header.salt, after.header.salt);
    assert_ne!(before.header.dek_nonce, after.header.dek_nonce);
    assert_ne!(before.wrapped_dek, after.wrapped_dek);

    assert!(matches!(
        store.unlock_with_password(&old_pw),
        Err(CryptoError::DecryptionFailed)
    ));
    let (unlocked, loaded) = store.unlock_with_password(&new_pw).unwrap();
    assert_eq!(loaded.accounts[0].cookie.expose_secret(), TEST_COOKIE);
    unlocked.lock();

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dpapi_and_password_mode_migration_and_save_nonce_rotation() {
    let (dir, path) = temp_vault_path("mode_migrate");
    let store = VaultStore::new(&path);
    let payload = sample_payload();
    // Non-48-byte wrapped DEK simulates variable-size Windows DPAPI blobs.
    let dpapi = MockDpapiProtector::new(0x7E, 180);
    let wrong_dpapi = MockDpapiProtector::new(0x11, 180);
    let pw = SecretString::from(NEW_PW);
    let params = Argon2Params::fast_for_tests();

    // Create in DPAPI mode.
    let (mut unlocked, _) = {
        let u = store.create_with_protector(&payload, &dpapi).unwrap();
        assert_eq!(u.mode(), ProtectorMode::Dpapi);
        u.lock();
        store.unlock_with_protector(&dpapi).unwrap()
    };

    // Wrong DPAPI key and mismatched password mode must fail.
    assert!(matches!(
        store.unlock_with_protector(&wrong_dpapi),
        Err(CryptoError::KeyProtector(_))
    ));
    assert!(matches!(
        store.unlock_with_password(&pw),
        Err(CryptoError::ModeMismatch {
            expected: ProtectorMode::Password,
            actual: ProtectorMode::Dpapi
        })
    ));

    // Save rotates payload_nonce with fresh randomness.
    let env1 = VaultEnvelope::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut updated = payload.clone();
    updated.accounts[0].alias = Some("Updated".to_owned());
    unlocked.save(&updated).unwrap();
    let env2 = VaultEnvelope::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_ne!(env1.payload_nonce, env2.payload_nonce);
    assert_ne!(env1.payload_ct, env2.payload_ct);

    // Migrate DPAPI -> Password without re-encrypting payload.
    unlocked.rewrap_with_password_params(&pw, params).unwrap();
    assert_eq!(unlocked.mode(), ProtectorMode::Password);
    let env3 = VaultEnvelope::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(env2.payload_nonce, env3.payload_nonce);
    assert_eq!(env2.payload_ct, env3.payload_ct);

    // Migrate Password -> DPAPI without re-encrypting payload.
    unlocked.rewrap_with_protector(&dpapi).unwrap();
    assert_eq!(unlocked.mode(), ProtectorMode::Dpapi);
    let env4 = VaultEnvelope::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(env3.payload_nonce, env4.payload_nonce);
    assert_eq!(env3.payload_ct, env4.payload_ct);
    unlocked.lock();

    // Tamper DPAPI header salt (AAD binding check).
    let mut bad = std::fs::read(&path).unwrap();
    bad[9] = 1;
    assert!(matches!(
        VaultEnvelope::from_bytes(&bad),
        Err(CryptoError::InvalidHeader(_))
    ));

    let (_u, reloaded) = store.unlock_with_protector(&dpapi).unwrap();
    assert_eq!(reloaded.accounts[0].alias.as_deref(), Some("Updated"));
    assert_eq!(reloaded.accounts[0].cookie.expose_secret(), TEST_COOKIE);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn portable_backup_export_import_roundtrip_and_independent_dek() {
    let payload = sample_payload();
    let backup_pw = SecretString::from("backup-only-passphrase");
    let params = Argon2Params::fast_for_tests();

    let backup_bytes =
        VaultStore::export_backup_bytes_with_params(&payload, &backup_pw, params).unwrap();
    let backup_env = VaultEnvelope::from_bytes(&backup_bytes).unwrap();
    assert_eq!(backup_env.header.mode, ProtectorMode::Password);

    // Ensure repeated exports produce distinct salts, nonces, and DEKs.
    let backup_bytes_2 =
        VaultStore::export_backup_bytes_with_params(&payload, &backup_pw, params).unwrap();
    let backup_env_2 = VaultEnvelope::from_bytes(&backup_bytes_2).unwrap();
    assert_ne!(backup_env.header.salt, backup_env_2.header.salt);
    assert_ne!(backup_env.payload_nonce, backup_env_2.payload_nonce);

    assert!(matches!(
        VaultStore::import_backup_bytes(&backup_bytes, &SecretString::from("wrong")),
        Err(CryptoError::DecryptionFailed)
    ));

    let restored = VaultStore::import_backup_bytes(&backup_bytes, &backup_pw).unwrap();
    assert_eq!(restored.accounts.len(), 1);
    assert_eq!(restored.accounts[0].cookie.expose_secret(), TEST_COOKIE);
}

#[test]
fn kdf_params_reject_dos_or_invalid_values() {
    assert!(
        Argon2Params {
            memory_kib: 0,
            iterations: 1,
            parallelism: 1,
        }
        .validate()
        .is_err()
    );

    assert!(
        Argon2Params {
            memory_kib: 1_000_000,
            iterations: 3,
            parallelism: 1,
        }
        .validate()
        .is_err()
    );

    assert!(
        Argon2Params {
            memory_kib: 8,
            iterations: 1,
            parallelism: 2, // requires >= 16 KiB
        }
        .validate()
        .is_err()
    );

    assert!(
        Argon2Params {
            memory_kib: 65_536,
            iterations: 0,
            parallelism: 1,
        }
        .validate()
        .is_err()
    );

    assert!(Argon2Params::recommended().validate().is_ok());
}

#[test]
fn smoke() {
    assert_eq!(crate::CRATE_NAME, "ram-crypto");
    assert_eq!(ram_core::CRATE_NAME, "ram-core");
}
