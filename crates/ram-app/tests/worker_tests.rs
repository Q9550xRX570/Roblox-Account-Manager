//! Headless end-to-end tests for the background `WorkerHandle` covering vault creation,
//! DPAPI <-> Password migration, encrypted backup export/import, and mocked Roblox cookie validation.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ram_app::worker::{WorkerCommand, WorkerEvent, WorkerHandle};
use ram_core::{KeyProtector, KeyProtectorError, ProtectorMode, SecretString, VaultPayload};
use ram_roblox::{ClientConfig, RobloxClient};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zeroize::Zeroizing;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(prefix: &str) -> PathBuf {
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "ram-app-worker-{prefix}-{}-{id}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Deterministic mock `KeyProtector` representing Windows DPAPI in Linux tests.
struct MockDpapi {
    key: u8,
}

impl KeyProtector for MockDpapi {
    fn mode_id(&self) -> ProtectorMode {
        ProtectorMode::Dpapi
    }

    fn wrap_dek(&self, dek: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, KeyProtectorError> {
        let mut out = Vec::with_capacity(32 + aad.len());
        out.extend(dek.iter().map(|b| b ^ self.key));
        out.extend_from_slice(aad);
        Ok(out)
    }

    fn unwrap_dek(
        &self,
        wrapped: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, KeyProtectorError> {
        if wrapped.len() != 32 + aad.len() || &wrapped[32..] != aad {
            return Err(KeyProtectorError::Failed("mock aad mismatch".to_owned()));
        }
        let mut dek = Zeroizing::new([0u8; 32]);
        for (i, b) in wrapped[..32].iter().enumerate() {
            dek[i] = b ^ self.key;
        }
        Ok(dek)
    }
}

fn recv_next(worker: &WorkerHandle) -> WorkerEvent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let events = worker.poll_events();
        if let Some(first) = events.into_iter().next() {
            return first;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for worker event"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn worker_vault_lifecycle_migration_and_backup() {
    let dir = temp_dir("lifecycle");
    let vault_path = dir.join("vault.ramv1");
    let backup_path = dir.join("backup.ramv1");
    let dpapi: Arc<dyn KeyProtector> = Arc::new(MockDpapi { key: 0x5A });
    let repaint = Arc::new(|| {});

    let worker = WorkerHandle::spawn(vault_path.clone(), Some(dpapi), None, repaint);

    // 1. Inspect missing vault -> first-run
    worker.send(WorkerCommand::InspectVault);
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultInspected {
            exists: false,
            mode: None,
            error: None
        }
    ));

    // 2. Create in mock DPAPI mode
    let initial = VaultPayload::default();
    worker.send(WorkerCommand::CreateVault {
        mode: ProtectorMode::Dpapi,
        password: None,
        initial_payload: initial.clone(),
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultUnlocked {
            mode: ProtectorMode::Dpapi,
            ..
        }
    ));

    // 3. Migrate DPAPI -> Master Password
    let pw_cmd = WorkerCommand::MigrateToPassword {
        new_password: SecretString::new("strong-pass-123".to_owned()),
    };
    let dbg_cmd = format!("{pw_cmd:?}");
    assert!(!dbg_cmd.contains("strong-pass-123"));
    worker.send(pw_cmd);
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::ModeMigrated {
            new_mode: ProtectorMode::Password
        }
    ));

    // 4. Lock & fail wrong password, then succeed with correct password
    worker.send(WorkerCommand::LockVault);
    worker.send(WorkerCommand::UnlockVault {
        mode: ProtectorMode::Password,
        password: Some(SecretString::new("wrong-pass".to_owned())),
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultUnlockFailed { .. }
    ));

    worker.send(WorkerCommand::UnlockVault {
        mode: ProtectorMode::Password,
        password: Some(SecretString::new("strong-pass-123".to_owned())),
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultUnlocked {
            mode: ProtectorMode::Password,
            ..
        }
    ));

    // 5. Export & import encrypted backup
    worker.send(WorkerCommand::ExportBackup {
        path: backup_path.clone(),
        payload: initial,
        password: SecretString::new("backup-pass-456".to_owned()),
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::BackupExported { .. }
    ));

    worker.send(WorkerCommand::ImportBackup {
        path: backup_path.clone(),
        password: SecretString::new("backup-pass-456".to_owned()),
        replace: false,
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::BackupImported { replace: false, .. }
    ));

    // 6. Migrate back Password -> DPAPI
    worker.send(WorkerCommand::MigrateToDpapi);
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::ModeMigrated {
            new_mode: ProtectorMode::Dpapi
        }
    ));

    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_validates_cookies_against_mock_roblox_without_leaking() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .and(header("cookie", ".ROBLOSECURITY=VALID_MOCK_COOKIE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 424242,
            "name": "MockPlayer",
            "displayName": "Mock Display"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .and(header("cookie", ".ROBLOSECURITY=EXPIRED_MOCK_COOKIE"))
        .respond_with(ResponseTemplate::new(401).set_body_string("unauthorized body"))
        .mount(&server)
        .await;

    let client = RobloxClient::with_config(ClientConfig::for_mock(server.uri())).unwrap();
    let dir = temp_dir("import");
    let vault_path = dir.join("vault.ramv1");
    let worker = WorkerHandle::spawn(vault_path, None, Some(client), Arc::new(|| {}));

    worker.send(WorkerCommand::ValidateAndImportCookies {
        cookies: vec![
            (1, SecretString::new("VALID_MOCK_COOKIE".to_owned())),
            (2, SecretString::new("EXPIRED_MOCK_COOKIE".to_owned())),
        ],
        group_id: None,
        tags: Vec::new(),
        single_alias: Some("MockMain".to_owned()),
    });

    let event = recv_next(&worker);
    let event_dbg = format!("{event:?}");
    assert!(!event_dbg.contains("VALID_MOCK_COOKIE"));
    assert!(!event_dbg.contains("EXPIRED_MOCK_COOKIE"));

    match event {
        WorkerEvent::ImportFinished {
            validated,
            failures,
            single_alias,
            ..
        } => {
            assert_eq!(validated.len(), 1);
            assert_eq!(validated[0].0, 1);
            assert_eq!(validated[0].1.id, 424242);
            assert_eq!(validated[0].1.name, "MockPlayer");
            assert_eq!(single_alias.as_deref(), Some("MockMain"));

            assert_eq!(failures.len(), 1);
            assert_eq!(failures[0].0, 2);
            assert!(!failures[0].1.contains("EXPIRED_MOCK_COOKIE"));
        }
        other => panic!("unexpected event: {other:?}"),
    }

    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}
