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

struct MockGuard {
    released: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for MockGuard {
    fn drop(&mut self) {
        self.released.store(true, Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct MockPlatform {
    launched_uris: Arc<std::sync::Mutex<Vec<String>>>,
    mutex_already_held: Arc<std::sync::atomic::AtomicBool>,
    guard_released: Arc<std::sync::atomic::AtomicBool>,
    window_count: Arc<std::sync::atomic::AtomicUsize>,
    last_tile: Arc<std::sync::Mutex<Option<((i32, i32), ram_core::TileLayout, i32)>>>,
}

impl MockPlatform {
    fn new() -> Self {
        Self {
            launched_uris: Arc::new(std::sync::Mutex::new(Vec::new())),
            mutex_already_held: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            guard_released: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            window_count: Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            last_tile: Arc::new(std::sync::Mutex::new(None)),
        }
    }
}

impl ram_app::worker::PlatformBackend for MockPlatform {
    type Guard = MockGuard;

    fn launch_uri(&self, uri: &SecretString) -> Result<(), ram_win32::PlatformError> {
        ram_win32::validate_roblox_launch_uri(uri.expose_secret())?;
        self.launched_uris
            .lock()
            .unwrap()
            .push(uri.expose_secret().to_owned());
        Ok(())
    }

    fn acquire_mutex(
        &self,
    ) -> Result<ram_app::worker::AcquireOutcome<Self::Guard>, ram_win32::PlatformError> {
        if self.mutex_already_held.load(Ordering::SeqCst) {
            return Ok(ram_app::worker::AcquireOutcome::AlreadyHeld);
        }
        self.guard_released.store(false, Ordering::SeqCst);
        Ok(ram_app::worker::AcquireOutcome::Acquired(MockGuard {
            released: Arc::clone(&self.guard_released),
        }))
    }

    fn enumerate_roblox_windows(&self) -> Result<Vec<ram_win32::WindowInfo>, ram_win32::PlatformError> {
        let count = self.window_count.load(Ordering::SeqCst);
        Ok((0..count)
            .map(|i| ram_win32::WindowInfo {
                hwnd: (i + 1) as isize,
                pid: (1000 + i) as u32,
                class_name: "WINDOWSCLIENT".to_owned(),
                title: "Roblox".to_owned(),
                is_minimized: false,
            })
            .collect())
    }

    fn tile_windows(
        &self,
        monitor_point: (i32, i32),
        layout: ram_core::TileLayout,
        gap_px: i32,
    ) -> Result<ram_win32::TileReport, ram_win32::PlatformError> {
        *self.last_tile.lock().unwrap() = Some((monitor_point, layout, gap_px));
        let count = self.window_count.load(Ordering::SeqCst);
        let work = ram_core::Rect::new(0, 0, 1920, 1040);
        Ok(ram_win32::TileReport {
            monitor: ram_win32::MonitorInfo {
                work_area: work,
                monitor_area: ram_core::Rect::new(0, 0, 1920, 1080),
                is_primary: monitor_point == (0, 0),
            },
            tiled_count: count,
            applied_rects: Vec::new(),
        })
    }
}

fn account_record(user_id: u64, username: &str, cookie: &str) -> ram_core::AccountRecord {
    ram_core::AccountRecord {
        id: ram_core::AccountId::new(format!("u-{user_id}")),
        user_id,
        username: username.to_owned(),
        display_name: None,
        alias: None,
        notes: String::new(),
        group_id: None,
        tags: Vec::new(),
        cookie: SecretString::new(cookie.to_owned()),
        presence: ram_core::PresenceState::Offline,
        created_at_unix: 100,
        updated_at_unix: 100,
        last_launched_unix: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_launches_with_csrf_ticket_and_redacts_secrets() {
    let server = MockServer::start().await;

    // First POST without CSRF -> 403 with x-csrf-token.
    Mock::given(method("POST"))
        .and(path("/v1/authentication-ticket"))
        .and(header("cookie", ".ROBLOSECURITY=LAUNCH_COOKIE_1"))
        .respond_with(ResponseTemplate::new(403).insert_header("x-csrf-token", "csrf-ok"))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    // Retried POST with CSRF -> 200 with ticket.
    Mock::given(method("POST"))
        .and(path("/v1/authentication-ticket"))
        .and(header("cookie", ".ROBLOSECURITY=LAUNCH_COOKIE_1"))
        .and(header("x-csrf-token", "csrf-ok"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("rbx-authentication-ticket", "SUPER_SECRET_TICKET_XYZ"),
        )
        .mount(&server)
        .await;

    let client = RobloxClient::with_config(ClientConfig::for_mock(server.uri())).unwrap();
    let platform = MockPlatform::new();
    let launched = Arc::clone(&platform.launched_uris);

    let dir = temp_dir("launch");
    let vault_path = dir.join("vault.ramv1");
    let dpapi: Arc<dyn KeyProtector> = Arc::new(MockDpapi { key: 0x33 });
    let worker = WorkerHandle::spawn_with_backend(
        vault_path,
        Some(dpapi),
        Some(client),
        platform,
        Arc::new(|| {}),
    );

    let payload = VaultPayload {
        accounts: vec![account_record(101, "Runner", "LAUNCH_COOKIE_1")],
        ..VaultPayload::default()
    };
    worker.send(WorkerCommand::CreateVault {
        mode: ProtectorMode::Dpapi,
        password: None,
        initial_payload: payload,
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultUnlocked { .. }
    ));

    let cmd = WorkerCommand::LaunchAccounts {
        accounts: vec![
            ram_app::state::LaunchAccountRef {
                account_id: ram_core::AccountId::new("u-101"),
                user_id: 101,
                username: "Runner".to_owned(),
            },
            ram_app::state::LaunchAccountRef {
                account_id: ram_core::AccountId::new("u-999"),
                user_id: 999,
                username: "Missing".to_owned(),
            },
        ],
        target: ram_core::LaunchTarget::PrivateServerLink {
            place_id: 2753915549,
            link_code: "SECRET_VIP_CODE".to_owned(),
            access_code: Some("SECRET_ACCESS_CODE".to_owned()),
        },
    };
    let cmd_dbg = format!("{cmd:?}");
    assert!(!cmd_dbg.contains("SECRET_VIP_CODE"));
    assert!(!cmd_dbg.contains("SECRET_ACCESS_CODE"));
    assert!(!cmd_dbg.contains("LAUNCH_COOKIE_1"));

    worker.send(cmd);
    let event = recv_next(&worker);
    let event_dbg = format!("{event:?}");
    assert!(!event_dbg.contains("SUPER_SECRET_TICKET_XYZ"));
    assert!(!event_dbg.contains("SECRET_VIP_CODE"));
    assert!(!event_dbg.contains("LAUNCH_COOKIE_1"));

    match event {
        WorkerEvent::LaunchFinished { outcomes } => {
            assert_eq!(outcomes.len(), 2);
            assert!(outcomes[0].result.is_ok());
            assert!(outcomes[1].result.is_err());
        }
        other => panic!("unexpected event: {other:?}"),
    }

    let uris = launched.lock().unwrap();
    assert_eq!(uris.len(), 1);
    assert!(uris[0].starts_with("roblox-player:1+launchmode:play+gameinfo:SUPER_SECRET_TICKET_XYZ"));
    assert!(uris[0].contains("RequestPrivateGame"));

    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_presence_headshot_cache_and_rate_limit() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/v1/presence/users"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "userPresences": [
                {
                    "userPresenceType": 2,
                    "userId": 101,
                    "lastLocation": "Test Game",
                    "placeId": 1818,
                    "rootPlaceId": 1818,
                    "gameId": "job-abc",
                    "universeId": 13058
                }
            ]
        })))
        .up_to_n_times(2)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v1/users/avatar-headshot"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                {
                    "targetId": 101,
                    "state": "Completed",
                    "imageUrl": "https://tr.rbxcdn.com/mock-headshot.png"
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut cfg = ClientConfig::for_mock(server.uri());
    cfg.max_rate_limit_retries = 0;
    let client = RobloxClient::with_config(cfg).unwrap();

    let dir = temp_dir("presence");
    let vault_path = dir.join("vault.ramv1");
    let dpapi: Arc<dyn KeyProtector> = Arc::new(MockDpapi { key: 0x44 });
    let worker = WorkerHandle::spawn_with_backend(
        vault_path,
        Some(dpapi),
        Some(client),
        MockPlatform::new(),
        Arc::new(|| {}),
    );

    worker.send(WorkerCommand::CreateVault {
        mode: ProtectorMode::Dpapi,
        password: None,
        initial_payload: VaultPayload {
            accounts: vec![account_record(101, "Watcher", "PRESENCE_COOKIE")],
            ..VaultPayload::default()
        },
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultUnlocked { .. }
    ));

    // First refresh populates both presence and avatar cache.
    worker.send(WorkerCommand::RefreshPresence {
        user_ids: vec![101],
        include_headshots: true,
    });
    match recv_next(&worker) {
        WorkerEvent::PresenceRefreshed {
            presences,
            headshots,
            avatar_cache_len,
            rate_limited_retry_ms,
            error,
            ..
        } => {
            assert!(error.is_none());
            assert!(rate_limited_retry_ms.is_none());
            assert_eq!(presences.len(), 1);
            assert!(matches!(
                presences[0].presence,
                ram_core::PresenceState::InGame {
                    place_id: Some(1818),
                    ..
                }
            ));
            assert_eq!(headshots.len(), 1);
            assert_eq!(avatar_cache_len, 1);
        }
        other => panic!("unexpected event: {other:?}"),
    }

    // Second refresh hits avatar cache (mock expects only 1 thumbnail HTTP request).
    worker.send(WorkerCommand::RefreshPresence {
        user_ids: vec![101],
        include_headshots: true,
    });
    match recv_next(&worker) {
        WorkerEvent::PresenceRefreshed {
            headshots,
            avatar_cache_len,
            error,
            ..
        } => {
            assert!(error.is_none());
            assert!(headshots.is_empty());
            assert_eq!(avatar_cache_len, 1);
        }
        other => panic!("unexpected event: {other:?}"),
    }

    // Mount 429 rate-limit response and confirm surfaced retry_after_ms.
    Mock::given(method("POST"))
        .and(path("/v1/presence/users"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .mount(&server)
        .await;

    worker.send(WorkerCommand::RefreshPresence {
        user_ids: vec![101],
        include_headshots: false,
    });
    match recv_next(&worker) {
        WorkerEvent::PresenceRefreshed {
            rate_limited_retry_ms,
            error,
            ..
        } => {
            assert!(rate_limited_retry_ms.is_some());
            assert!(error.is_some());
        }
        other => panic!("unexpected event: {other:?}"),
    }

    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn worker_multi_instance_tiling_and_graceful_shutdown() {
    let platform = MockPlatform::new();
    let already_held = Arc::clone(&platform.mutex_already_held);
    let guard_released = Arc::clone(&platform.guard_released);
    let last_tile = Arc::clone(&platform.last_tile);

    let dir = temp_dir("shutdown");
    let vault_path = dir.join("vault.ramv1");
    let dpapi: Arc<dyn KeyProtector> = Arc::new(MockDpapi { key: 0x77 });
    let worker = WorkerHandle::spawn_with_backend(
        vault_path,
        Some(dpapi),
        None,
        platform,
        Arc::new(|| {}),
    );

    worker.send(WorkerCommand::CreateVault {
        mode: ProtectorMode::Dpapi,
        password: None,
        initial_payload: VaultPayload {
            accounts: vec![account_record(55, "GuardTest", "COOKIE_TO_WIPE")],
            ..VaultPayload::default()
        },
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::VaultUnlocked { .. }
    ));

    // When Roblox already holds the mutex, report AlreadyRunning.
    already_held.store(true, Ordering::SeqCst);
    worker.send(WorkerCommand::SetMultiInstance { enabled: true });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::MultiInstanceStatusChanged {
            status: ram_app::state::MultiInstanceStatus::AlreadyRunning
        }
    ));

    // Acquire guard successfully.
    already_held.store(false, Ordering::SeqCst);
    worker.send(WorkerCommand::SetMultiInstance { enabled: true });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::MultiInstanceStatusChanged {
            status: ram_app::state::MultiInstanceStatus::Active
        }
    ));
    assert!(!guard_released.load(Ordering::SeqCst));

    // Count windows and tile.
    worker.send(WorkerCommand::RefreshRobloxWindows);
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::RobloxWindowsCounted {
            count: Some(2),
            error: None
        }
    ));

    worker.send(WorkerCommand::TileRobloxWindows {
        monitor_point: (1920, 0),
        layout: ram_core::TileLayout::Cascade,
        gap_px: 120,
    });
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::WindowsTiled {
            tiled_count: 2,
            layout: ram_core::TileLayout::Cascade,
            error: None
        }
    ));
    assert_eq!(
        *last_tile.lock().unwrap(),
        Some(((1920, 0), ram_core::TileLayout::Cascade, 64))
    );

    // Graceful shutdown releases guard and emits ShutdownComplete.
    worker.send(WorkerCommand::Shutdown);
    assert!(matches!(
        recv_next(&worker),
        WorkerEvent::ShutdownComplete
    ));
    assert!(guard_released.load(Ordering::SeqCst));

    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}
