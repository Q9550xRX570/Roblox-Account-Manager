//! Non-blocking background worker owning the unlocked vault handle and async Roblox client.
//!
//! Security & UX invariants:
//! - The `UnlockedVault` (and its 32-byte DEK) lives exclusively inside this worker thread and is
//!   dropped/zeroized immediately on lock or shutdown.
//! - Disk I/O, `Argon2id` key derivation, and `reqwest` HTTPS calls never block the `eframe` UI thread.
//! - Neither commands nor events format or log raw cookies, passwords, or keys.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use ram_core::{
    KeyProtector, LaunchTarget, ProtectorMode, SecretString, Tag, TileLayout, VaultPayload,
};
use ram_crypto::{UnlockedVault, VaultStore};
use ram_roblox::{AuthenticatedUser, HeadshotSize, RobloxClient, RobloxError, UserPresence};
use ram_win32::{MultiInstanceGuard, MutexAcquireResult, PlatformError, TileReport, WindowInfo};

use crate::platform::now_unix_secs;
use crate::state::{
    AvatarHeadshotCache, CachedAvatarHeadshot, LaunchAccountRef, LaunchOutcome, MultiInstanceStatus,
};

/// Outcome of attempting to acquire the opt-in Roblox multi-instance mutex.
#[derive(Debug)]
pub enum AcquireOutcome<G> {
    Acquired(G),
    AlreadyHeld,
}

/// Platform operations owned by the worker thread (strictly delegated to `ram-win32` in production).
///
/// The associated `Guard` type intentionally does not require `Send` so thread-affine Win32
/// mutex handles (`MultiInstanceGuard`) remain strictly pinned to the worker thread.
pub trait PlatformBackend: Send + 'static {
    type Guard;

    fn launch_uri(&self, uri: &SecretString) -> Result<(), PlatformError>;
    fn acquire_mutex(&self) -> Result<AcquireOutcome<Self::Guard>, PlatformError>;
    fn enumerate_roblox_windows(&self) -> Result<Vec<WindowInfo>, PlatformError>;
    fn tile_windows(
        &self,
        monitor_point: (i32, i32),
        layout: TileLayout,
        gap_px: i32,
    ) -> Result<TileReport, PlatformError>;
}

/// Default production backend delegating strictly to `ram-win32`.
#[derive(Debug, Default)]
pub struct Win32Platform;

impl PlatformBackend for Win32Platform {
    type Guard = MultiInstanceGuard;

    fn launch_uri(&self, uri: &SecretString) -> Result<(), PlatformError> {
        ram_win32::launch_roblox_uri(uri)
    }

    fn acquire_mutex(&self) -> Result<AcquireOutcome<Self::Guard>, PlatformError> {
        match MultiInstanceGuard::acquire_roblox_singleton()? {
            MutexAcquireResult::Acquired(guard) => Ok(AcquireOutcome::Acquired(guard)),
            MutexAcquireResult::AlreadyHeld => Ok(AcquireOutcome::AlreadyHeld),
        }
    }

    fn enumerate_roblox_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        ram_win32::enumerate_roblox_windows()
    }

    fn tile_windows(
        &self,
        monitor_point: (i32, i32),
        layout: TileLayout,
        gap_px: i32,
    ) -> Result<TileReport, PlatformError> {
        ram_win32::tile_roblox_windows_on_monitor(monitor_point, layout, gap_px)
    }
}

/// Commands sent from the UI thread to the background worker.
pub enum WorkerCommand {
    InspectVault,
    CreateVault {
        mode: ProtectorMode,
        password: Option<SecretString>,
        initial_payload: VaultPayload,
    },
    UnlockVault {
        mode: ProtectorMode,
        password: Option<SecretString>,
    },
    LockVault,
    SavePayload {
        payload: VaultPayload,
    },
    ValidateAndImportCookies {
        cookies: Vec<(usize, SecretString)>,
        group_id: Option<String>,
        tags: Vec<Tag>,
        single_alias: Option<String>,
    },
    LaunchAccounts {
        accounts: Vec<LaunchAccountRef>,
        target: LaunchTarget,
    },
    LaunchSmallServer {
        accounts: Vec<LaunchAccountRef>,
        place_id: u64,
    },
    LaunchJoinUser {
        accounts: Vec<LaunchAccountRef>,
        target_user_id: u64,
    },
    RefreshPresence {
        user_ids: Vec<u64>,
        include_headshots: bool,
    },
    SetMultiInstance {
        enabled: bool,
    },
    RefreshRobloxWindows,
    TileRobloxWindows {
        monitor_point: (i32, i32),
        layout: TileLayout,
        gap_px: i32,
    },
    MigrateToPassword {
        new_password: SecretString,
    },
    MigrateToDpapi,
    ExportBackup {
        path: PathBuf,
        payload: VaultPayload,
        password: SecretString,
    },
    ImportBackup {
        path: PathBuf,
        password: SecretString,
        replace: bool,
    },
    RestoreBackupIntoNewVault {
        backup_path: PathBuf,
        backup_password: SecretString,
        mode: ProtectorMode,
        vault_password: Option<SecretString>,
    },
    Shutdown,
}

fn format_redacted_launch_target(target: &LaunchTarget, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match target {
        LaunchTarget::PlaceId { place_id } => f
            .debug_struct("PlaceId")
            .field("place_id", place_id)
            .finish(),
        LaunchTarget::PlaceJob { place_id, .. } => f
            .debug_struct("PlaceJob")
            .field("place_id", place_id)
            .field("job_id", &"[REDACTED]")
            .finish(),
        LaunchTarget::PrivateServerLink { place_id, .. } => f
            .debug_struct("PrivateServerLink")
            .field("place_id", place_id)
            .field("link_code", &"[REDACTED]")
            .field("access_code", &"[REDACTED]")
            .finish(),
    }
}

struct RedactedLaunchTarget<'a>(&'a LaunchTarget);

impl fmt::Debug for RedactedLaunchTarget<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_redacted_launch_target(self.0, f)
    }
}

impl fmt::Debug for WorkerCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InspectVault => f.write_str("InspectVault"),
            Self::CreateVault { mode, .. } => f
                .debug_struct("CreateVault")
                .field("mode", mode)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::UnlockVault { mode, .. } => f
                .debug_struct("UnlockVault")
                .field("mode", mode)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::LockVault => f.write_str("LockVault"),
            Self::SavePayload { .. } => f.write_str("SavePayload"),
            Self::ValidateAndImportCookies { cookies, .. } => f
                .debug_struct("ValidateAndImportCookies")
                .field("count", &cookies.len())
                .finish(),
            Self::LaunchAccounts { accounts, target } => f
                .debug_struct("LaunchAccounts")
                .field("count", &accounts.len())
                .field("target", &RedactedLaunchTarget(target))
                .finish(),
            Self::LaunchSmallServer { accounts, place_id } => f
                .debug_struct("LaunchSmallServer")
                .field("count", &accounts.len())
                .field("place_id", place_id)
                .finish(),
            Self::LaunchJoinUser {
                accounts,
                target_user_id,
            } => f
                .debug_struct("LaunchJoinUser")
                .field("count", &accounts.len())
                .field("target_user_id", target_user_id)
                .finish(),
            Self::RefreshPresence {
                user_ids,
                include_headshots,
            } => f
                .debug_struct("RefreshPresence")
                .field("count", &user_ids.len())
                .field("include_headshots", include_headshots)
                .finish(),
            Self::SetMultiInstance { enabled } => f
                .debug_struct("SetMultiInstance")
                .field("enabled", enabled)
                .finish(),
            Self::RefreshRobloxWindows => f.write_str("RefreshRobloxWindows"),
            Self::TileRobloxWindows {
                monitor_point,
                layout,
                gap_px,
            } => f
                .debug_struct("TileRobloxWindows")
                .field("monitor_point", monitor_point)
                .field("layout", layout)
                .field("gap_px", gap_px)
                .finish(),
            Self::MigrateToPassword { .. } => f.write_str("MigrateToPassword([REDACTED])"),
            Self::MigrateToDpapi => f.write_str("MigrateToDpapi"),
            Self::ExportBackup { path, .. } => f
                .debug_struct("ExportBackup")
                .field("path", path)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::ImportBackup { path, replace, .. } => f
                .debug_struct("ImportBackup")
                .field("path", path)
                .field("replace", replace)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::RestoreBackupIntoNewVault {
                backup_path, mode, ..
            } => f
                .debug_struct("RestoreBackupIntoNewVault")
                .field("backup_path", backup_path)
                .field("mode", mode)
                .field("passwords", &"[REDACTED]")
                .finish(),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// Events emitted from the background worker back to the UI thread.
pub enum WorkerEvent {
    VaultInspected {
        exists: bool,
        mode: Option<ProtectorMode>,
        error: Option<String>,
    },
    VaultUnlocked {
        mode: ProtectorMode,
        payload: VaultPayload,
    },
    VaultUnlockFailed {
        error: String,
    },
    VaultSaved {
        error: Option<String>,
    },
    ImportFinished {
        validated: Vec<(usize, AuthenticatedUser, SecretString)>,
        failures: Vec<(usize, String)>,
        group_id: Option<String>,
        tags: Vec<Tag>,
        single_alias: Option<String>,
    },
    LaunchFinished {
        outcomes: Vec<LaunchOutcome>,
    },
    PresenceRefreshed {
        presences: Vec<UserPresence>,
        headshots: Vec<CachedAvatarHeadshot>,
        avatar_cache_len: usize,
        rate_limited_retry_ms: Option<u64>,
        error: Option<String>,
        updated_at_unix: i64,
    },
    MultiInstanceStatusChanged {
        status: MultiInstanceStatus,
    },
    RobloxWindowsCounted {
        count: Option<usize>,
        error: Option<String>,
    },
    WindowsTiled {
        tiled_count: usize,
        layout: TileLayout,
        error: Option<String>,
    },
    ModeMigrated {
        new_mode: ProtectorMode,
    },
    ModeMigrationFailed {
        error: String,
    },
    BackupExported {
        path: PathBuf,
    },
    BackupExportFailed {
        error: String,
    },
    BackupImported {
        payload: VaultPayload,
        replace: bool,
    },
    BackupImportFailed {
        error: String,
    },
    ShutdownComplete,
}

impl fmt::Debug for WorkerEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VaultInspected { exists, mode, .. } => f
                .debug_struct("VaultInspected")
                .field("exists", exists)
                .field("mode", mode)
                .finish(),
            Self::VaultUnlocked { mode, .. } => {
                f.debug_struct("VaultUnlocked").field("mode", mode).finish()
            }
            Self::VaultUnlockFailed { error } => f
                .debug_struct("VaultUnlockFailed")
                .field("error", error)
                .finish(),
            Self::VaultSaved { error } => {
                f.debug_struct("VaultSaved").field("error", error).finish()
            }
            Self::ImportFinished {
                validated,
                failures,
                ..
            } => f
                .debug_struct("ImportFinished")
                .field("validated", &validated.len())
                .field("failures", &failures.len())
                .finish(),
            Self::LaunchFinished { outcomes } => f
                .debug_struct("LaunchFinished")
                .field("count", &outcomes.len())
                .field("ok", &outcomes.iter().filter(|o| o.result.is_ok()).count())
                .finish(),
            Self::PresenceRefreshed {
                presences,
                headshots,
                avatar_cache_len,
                rate_limited_retry_ms,
                error,
                updated_at_unix,
            } => f
                .debug_struct("PresenceRefreshed")
                .field("presences", &presences.len())
                .field("headshots", &headshots.len())
                .field("avatar_cache_len", avatar_cache_len)
                .field("rate_limited_retry_ms", rate_limited_retry_ms)
                .field("error", error)
                .field("updated_at_unix", updated_at_unix)
                .finish(),
            Self::MultiInstanceStatusChanged { status } => f
                .debug_struct("MultiInstanceStatusChanged")
                .field("status", status)
                .finish(),
            Self::RobloxWindowsCounted { count, error } => f
                .debug_struct("RobloxWindowsCounted")
                .field("count", count)
                .field("error", error)
                .finish(),
            Self::WindowsTiled {
                tiled_count,
                layout,
                error,
            } => f
                .debug_struct("WindowsTiled")
                .field("tiled_count", tiled_count)
                .field("layout", layout)
                .field("error", error)
                .finish(),
            Self::ModeMigrated { new_mode } => f
                .debug_struct("ModeMigrated")
                .field("new_mode", new_mode)
                .finish(),
            Self::ModeMigrationFailed { error } => f
                .debug_struct("ModeMigrationFailed")
                .field("error", error)
                .finish(),
            Self::BackupExported { path } => f
                .debug_struct("BackupExported")
                .field("path", path)
                .finish(),
            Self::BackupExportFailed { error } => f
                .debug_struct("BackupExportFailed")
                .field("error", error)
                .finish(),
            Self::BackupImported { replace, .. } => f
                .debug_struct("BackupImported")
                .field("replace", replace)
                .finish(),
            Self::BackupImportFailed { error } => f
                .debug_struct("BackupImportFailed")
                .field("error", error)
                .finish(),
            Self::ShutdownComplete => f.write_str("ShutdownComplete"),
        }
    }
}

/// Sensitive and thread-affine state owned exclusively by the worker thread.
struct WorkerState<G> {
    unlocked: Option<UnlockedVault>,
    cookie_cache: HashMap<u64, SecretString>,
    avatar_cache: AvatarHeadshotCache,
    multi_instance_guard: Option<G>,
    tracker_seq: u64,
}

impl<G> Default for WorkerState<G> {
    fn default() -> Self {
        Self {
            unlocked: None,
            cookie_cache: HashMap::new(),
            avatar_cache: AvatarHeadshotCache::default(),
            multi_instance_guard: None,
            tracker_seq: 0,
        }
    }
}

impl<G> WorkerState<G> {
    fn sync_cookie_cache(&mut self, payload: &VaultPayload) {
        let valid_ids: HashSet<u64> = payload.accounts.iter().map(|a| a.user_id).collect();
        let stale_ids: Vec<u64> = self
            .cookie_cache
            .keys()
            .copied()
            .filter(|id| !valid_ids.contains(id))
            .collect();
        for id in stale_ids {
            if let Some(mut cookie) = self.cookie_cache.remove(&id) {
                cookie.clear();
            }
        }
        for acc in &payload.accounts {
            if !acc.cookie.is_empty() {
                if let Some(mut prev) = self.cookie_cache.insert(acc.user_id, acc.cookie.clone()) {
                    prev.clear();
                }
            } else if let Some(mut prev) = self.cookie_cache.remove(&acc.user_id) {
                prev.clear();
            }
        }
    }

    fn clear_secrets(&mut self) {
        for (_, mut cookie) in self.cookie_cache.drain() {
            cookie.clear();
        }
        self.avatar_cache.clear();
        if let Some(vault) = self.unlocked.take() {
            vault.lock();
        }
    }

    fn shutdown(&mut self) {
        let had_guard = self.multi_instance_guard.take().is_some();
        let cached_cookies = self.cookie_cache.len();
        let had_vault = self.unlocked.is_some();
        self.clear_secrets();
        tracing::info!(
            had_guard,
            cached_cookies,
            had_vault,
            "Worker shut down; mutex released and secrets zeroized"
        );
    }

    fn next_browser_tracker_id(&mut self, user_id: u64) -> u64 {
        self.tracker_seq = self.tracker_seq.wrapping_add(1);
        let ts = u64::try_from(now_unix_secs()).unwrap_or(0);
        // Deterministic-free positive identifier suitable for Roblox PlaceLauncher URLs.
        let mixed = ts
            .wrapping_mul(1_000_003)
            .wrapping_add(user_id.wrapping_mul(97))
            .wrapping_add(self.tracker_seq);
        mixed.max(1)
    }

    fn pick_presence_cookie(&self, user_ids: &[u64]) -> Option<SecretString> {
        for &id in user_ids {
            if let Some(cookie) = self.cookie_cache.get(&id)
                && !cookie.is_empty()
            {
                return Some(cookie.clone());
            }
        }
        self.cookie_cache.values().find(|c| !c.is_empty()).cloned()
    }
}

impl<G> Drop for WorkerState<G> {
    fn drop(&mut self) {
        let _ = self.multi_instance_guard.take();
        self.clear_secrets();
    }
}

/// Handle owned by the UI thread to send commands and poll non-blocking events.
pub struct WorkerHandle {
    tx: Sender<WorkerCommand>,
    rx: Receiver<WorkerEvent>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    /// Spawn the background worker thread using the production [`Win32Platform`] backend.
    pub fn spawn(
        vault_path: PathBuf,
        dpapi_protector: Option<Arc<dyn KeyProtector>>,
        roblox_client: Option<RobloxClient>,
        on_event: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self::spawn_with_backend(
            vault_path,
            dpapi_protector,
            roblox_client,
            Win32Platform,
            on_event,
        )
    }

    /// Spawn the background worker thread with a custom [`PlatformBackend`] (for Linux unit tests).
    pub fn spawn_with_backend<P: PlatformBackend>(
        vault_path: PathBuf,
        dpapi_protector: Option<Arc<dyn KeyProtector>>,
        roblox_client: Option<RobloxClient>,
        platform: P,
        on_event: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();

        let thread = thread::Builder::new()
            .name("ram-worker".to_owned())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_io()
                    .enable_time()
                    .build();

                let runtime = match runtime {
                    Ok(rt) => rt,
                    Err(err) => {
                        tracing::error!(error = %err, "Failed to initialize async worker runtime");
                        return;
                    }
                };

                let store = VaultStore::new(vault_path);
                let client = roblox_client.or_else(|| match RobloxClient::new() {
                    Ok(c) => Some(c),
                    Err(err) => {
                        tracing::error!(error = %err, "Failed to initialize Roblox HTTP client");
                        None
                    }
                });

                let mut state: WorkerState<P::Guard> = WorkerState::default();

                while let Ok(cmd) = cmd_rx.recv() {
                    let is_shutdown = matches!(cmd, WorkerCommand::Shutdown);
                    let events = handle_command(
                        cmd,
                        &store,
                        dpapi_protector.as_deref(),
                        client.as_ref(),
                        &platform,
                        &mut state,
                        &runtime,
                    );
                    for event in events {
                        if evt_tx.send(event).is_err() {
                            state.shutdown();
                            return;
                        }
                        on_event();
                    }
                    if is_shutdown {
                        break;
                    }
                }

                state.shutdown();
            })
            .expect("failed to spawn ram-worker thread");

        Self {
            tx: cmd_tx,
            rx: evt_rx,
            thread: Some(thread),
        }
    }

    /// Enqueue a command without blocking the UI thread.
    pub fn send(&self, cmd: WorkerCommand) {
        if let Err(err) = self.tx.send(cmd) {
            tracing::warn!(cmd = ?err.0, "Worker channel closed; dropping command");
        }
    }

    /// Drain all currently available worker events without blocking.
    pub fn poll_events(&self) -> Vec<WorkerEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            events.push(event);
        }
        events
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn handle_command<P: PlatformBackend>(
    cmd: WorkerCommand,
    store: &VaultStore,
    dpapi: Option<&dyn KeyProtector>,
    client: Option<&RobloxClient>,
    platform: &P,
    state: &mut WorkerState<P::Guard>,
    runtime: &tokio::runtime::Runtime,
) -> Vec<WorkerEvent> {
    match cmd {
        WorkerCommand::InspectVault => {
            if !store.exists() {
                tracing::info!("No vault found; entering first-run setup");
                return vec![WorkerEvent::VaultInspected {
                    exists: false,
                    mode: None,
                    error: None,
                }];
            }
            match store.inspect_header() {
                Ok(header) => {
                    tracing::info!(mode = ?header.mode, "Inspected existing vault header");
                    vec![WorkerEvent::VaultInspected {
                        exists: true,
                        mode: Some(header.mode),
                        error: None,
                    }]
                }
                Err(err) => {
                    tracing::error!(error = %err, "Failed to inspect vault header");
                    vec![WorkerEvent::VaultInspected {
                        exists: true,
                        mode: None,
                        error: Some(err.to_string()),
                    }]
                }
            }
        }
        WorkerCommand::CreateVault {
            mode,
            password,
            initial_payload,
        } => {
            let res = match mode {
                ProtectorMode::Dpapi => match dpapi {
                    Some(protector) => store.create_with_protector(&initial_payload, protector),
                    None => Err(ram_crypto::CryptoError::KeyProtector(
                        ram_core::KeyProtectorError::Unavailable,
                    )),
                },
                ProtectorMode::Password => match password.as_ref() {
                    Some(pw) => store.create_with_password(&initial_payload, pw),
                    None => Err(ram_crypto::CryptoError::EmptyPassword),
                },
            };
            match res {
                Ok(vault) => {
                    tracing::info!(mode = ?vault.mode(), "Created new vault");
                    state.sync_cookie_cache(&initial_payload);
                    state.unlocked = Some(vault);
                    vec![WorkerEvent::VaultUnlocked {
                        mode,
                        payload: initial_payload,
                    }]
                }
                Err(err) => {
                    tracing::warn!(mode = ?mode, error = %err, "Vault creation failed");
                    vec![WorkerEvent::VaultUnlockFailed {
                        error: err.to_string(),
                    }]
                }
            }
        }
        WorkerCommand::UnlockVault { mode, password } => {
            let res = match mode {
                ProtectorMode::Dpapi => match dpapi {
                    Some(protector) => store.unlock_with_protector(protector),
                    None => Err(ram_crypto::CryptoError::KeyProtector(
                        ram_core::KeyProtectorError::Unavailable,
                    )),
                },
                ProtectorMode::Password => match password.as_ref() {
                    Some(pw) => store.unlock_with_password(pw),
                    None => Err(ram_crypto::CryptoError::EmptyPassword),
                },
            };
            match res {
                Ok((vault, payload)) => {
                    tracing::info!(
                        mode = ?vault.mode(),
                        accounts = payload.accounts.len(),
                        "Vault unlocked"
                    );
                    let active_mode = vault.mode();
                    state.sync_cookie_cache(&payload);
                    state.unlocked = Some(vault);
                    vec![WorkerEvent::VaultUnlocked {
                        mode: active_mode,
                        payload,
                    }]
                }
                Err(err) => {
                    tracing::warn!(mode = ?mode, error = %err, "Vault unlock failed");
                    vec![WorkerEvent::VaultUnlockFailed {
                        error: err.to_string(),
                    }]
                }
            }
        }
        WorkerCommand::LockVault => {
            let had_vault = state.unlocked.is_some();
            state.clear_secrets();
            if had_vault {
                tracing::info!("Vault locked; DEK and cached cookies zeroized");
            }
            Vec::new()
        }
        WorkerCommand::SavePayload { payload } => {
            if state.unlocked.is_none() {
                return vec![WorkerEvent::VaultSaved {
                    error: Some("Vault is locked.".to_owned()),
                }];
            }
            state.sync_cookie_cache(&payload);
            let Some(vault) = state.unlocked.as_mut() else {
                return vec![WorkerEvent::VaultSaved {
                    error: Some("Vault is locked.".to_owned()),
                }];
            };
            match vault.save(&payload) {
                Ok(()) => {
                    tracing::debug!(accounts = payload.accounts.len(), "Vault saved atomically");
                    vec![WorkerEvent::VaultSaved { error: None }]
                }
                Err(err) => {
                    tracing::error!(error = %err, "Failed to save vault");
                    vec![WorkerEvent::VaultSaved {
                        error: Some(err.to_string()),
                    }]
                }
            }
        }
        WorkerCommand::ValidateAndImportCookies {
            cookies,
            group_id,
            tags,
            single_alias,
        } => {
            let Some(roblox) = client else {
                let failures = cookies
                    .into_iter()
                    .map(|(idx, _)| (idx, "Roblox HTTP client is unavailable.".to_owned()))
                    .collect();
                return vec![WorkerEvent::ImportFinished {
                    validated: Vec::new(),
                    failures,
                    group_id,
                    tags,
                    single_alias,
                }];
            };

            let mut validated = Vec::new();
            let mut failures = Vec::new();
            runtime.block_on(async {
                for (index, cookie) in cookies {
                    match roblox.get_authenticated_user(&cookie).await {
                        Ok(user) => {
                            tracing::info!(
                                item = index,
                                user_id = user.id,
                                "Validated imported account"
                            );
                            if state.unlocked.is_some()
                                && let Some(mut prev) =
                                    state.cookie_cache.insert(user.id, cookie.clone())
                            {
                                prev.clear();
                            }
                            validated.push((index, user, cookie));
                        }
                        Err(err) => {
                            tracing::warn!(
                                item = index,
                                error = %err,
                                "Rejected imported cookie"
                            );
                            failures.push((index, err.to_string()));
                        }
                    }
                }
            });

            vec![WorkerEvent::ImportFinished {
                validated,
                failures,
                group_id,
                tags,
                single_alias,
            }]
        }
        WorkerCommand::LaunchAccounts { accounts, target } => {
            launch_accounts_with_target(accounts, target, state, client, runtime, platform)
        }
        WorkerCommand::LaunchSmallServer { accounts, place_id } => {
            let Some(roblox) = client else {
                let outcomes = accounts
                    .into_iter()
                    .map(|acct| LaunchOutcome {
                        account_id: acct.account_id,
                        user_id: acct.user_id,
                        username: acct.username,
                        result: Err("Roblox HTTP client is unavailable.".to_owned()),
                    })
                    .collect();
                return vec![WorkerEvent::LaunchFinished { outcomes }];
            };

            let server_res = runtime.block_on(roblox.find_small_public_server(place_id));
            match server_res {
                Ok(Some(server)) => {
                    tracing::info!(
                        place_id,
                        playing = server.playing,
                        max_players = server.max_players,
                        "Selected small public server"
                    );
                    let target = LaunchTarget::PlaceJob {
                        place_id,
                        job_id: server.id,
                    };
                    launch_accounts_with_target(accounts, target, state, client, runtime, platform)
                }
                Ok(None) => {
                    let outcomes = accounts
                        .into_iter()
                        .map(|acct| LaunchOutcome {
                            account_id: acct.account_id,
                            user_id: acct.user_id,
                            username: acct.username,
                            result: Err(
                                "No open public servers found for this Place ID.".to_owned()
                            ),
                        })
                        .collect();
                    vec![WorkerEvent::LaunchFinished { outcomes }]
                }
                Err(err) => {
                    let outcomes = accounts
                        .into_iter()
                        .map(|acct| LaunchOutcome {
                            account_id: acct.account_id,
                            user_id: acct.user_id,
                            username: acct.username,
                            result: Err(format!("Small server lookup failed: {err}")),
                        })
                        .collect();
                    vec![WorkerEvent::LaunchFinished { outcomes }]
                }
            }
        }
        WorkerCommand::LaunchJoinUser {
            accounts,
            target_user_id,
        } => {
            let Some(roblox) = client else {
                let outcomes = accounts
                    .into_iter()
                    .map(|acct| LaunchOutcome {
                        account_id: acct.account_id,
                        user_id: acct.user_id,
                        username: acct.username,
                        result: Err("Roblox HTTP client is unavailable.".to_owned()),
                    })
                    .collect();
                return vec![WorkerEvent::LaunchFinished { outcomes }];
            };

            let Some(query_cookie) = accounts
                .first()
                .and_then(|a| state.cookie_cache.get(&a.user_id).cloned())
            else {
                let outcomes = accounts
                    .into_iter()
                    .map(|acct| LaunchOutcome {
                        account_id: acct.account_id,
                        user_id: acct.user_id,
                        username: acct.username,
                        result: Err(
                            "Unlock the vault with at least one selected account first.".to_owned()
                        ),
                    })
                    .collect();
                return vec![WorkerEvent::LaunchFinished { outcomes }];
            };

            let mut cookie = query_cookie;
            let presence_res = runtime.block_on(roblox.get_presences(&cookie, &[target_user_id]));
            cookie.clear();
            drop(cookie);

            match presence_res {
                Ok(list) => {
                    let target_opt = list.into_iter().find_map(|p| match p.presence {
                        ram_core::PresenceState::InGame {
                            place_id: Some(place_id),
                            job_id: Some(job_id),
                            ..
                        } if !job_id.trim().is_empty() => {
                            Some(LaunchTarget::PlaceJob { place_id, job_id })
                        }
                        ram_core::PresenceState::InGame {
                            place_id: Some(place_id),
                            ..
                        } => Some(LaunchTarget::PlaceId { place_id }),
                        _ => None,
                    });
                    if let Some(target) = target_opt {
                        launch_accounts_with_target(
                            accounts, target, state, client, runtime, platform,
                        )
                    } else {
                        let outcomes = accounts
                            .into_iter()
                            .map(|acct| LaunchOutcome {
                                account_id: acct.account_id,
                                user_id: acct.user_id,
                                username: acct.username,
                                result: Err(
                                    "That user is not currently in a joinable game (or joins are restricted)."
                                        .to_owned(),
                                ),
                            })
                            .collect();
                        vec![WorkerEvent::LaunchFinished { outcomes }]
                    }
                }
                Err(err) => {
                    let outcomes = accounts
                        .into_iter()
                        .map(|acct| LaunchOutcome {
                            account_id: acct.account_id,
                            user_id: acct.user_id,
                            username: acct.username,
                            result: Err(format!("User presence lookup failed: {err}")),
                        })
                        .collect();
                    vec![WorkerEvent::LaunchFinished { outcomes }]
                }
            }
        }
        WorkerCommand::RefreshPresence {
            user_ids,
            include_headshots,
        } => {
            let now_unix = now_unix_secs();
            if user_ids.is_empty() {
                return vec![WorkerEvent::PresenceRefreshed {
                    presences: Vec::new(),
                    headshots: Vec::new(),
                    avatar_cache_len: state.avatar_cache.len(),
                    rate_limited_retry_ms: None,
                    error: None,
                    updated_at_unix: now_unix,
                }];
            }

            let Some(roblox) = client else {
                return vec![WorkerEvent::PresenceRefreshed {
                    presences: Vec::new(),
                    headshots: Vec::new(),
                    avatar_cache_len: state.avatar_cache.len(),
                    rate_limited_retry_ms: None,
                    error: Some("Roblox HTTP client is unavailable.".to_owned()),
                    updated_at_unix: now_unix,
                }];
            };

            let Some(mut cookie) = state.pick_presence_cookie(&user_ids) else {
                return vec![WorkerEvent::PresenceRefreshed {
                    presences: Vec::new(),
                    headshots: Vec::new(),
                    avatar_cache_len: state.avatar_cache.len(),
                    rate_limited_retry_ms: None,
                    error: Some(
                        "No unlocked account cookie available for presence lookup.".to_owned(),
                    ),
                    updated_at_unix: now_unix,
                }];
            };

            let presence_res = runtime.block_on(roblox.get_presences(&cookie, &user_ids));
            cookie.clear();
            drop(cookie);

            match presence_res {
                Ok(presences) => {
                    let mut fetched_headshots = Vec::new();
                    if include_headshots {
                        let missing = state.avatar_cache.missing_user_ids(&user_ids);
                        if !missing.is_empty() {
                            match runtime.block_on(
                                roblox.get_headshot_thumbnails(&missing, HeadshotSize::Px48),
                            ) {
                                Ok(items) => {
                                    for item in items {
                                        let entry = CachedAvatarHeadshot {
                                            user_id: item.target_id,
                                            state: item.state,
                                            image_url: item.image_url,
                                            fetched_at_unix: now_unix,
                                        };
                                        state.avatar_cache.insert(entry.clone());
                                        fetched_headshots.push(entry);
                                    }
                                }
                                Err(err) => {
                                    tracing::warn!(
                                        error = %err,
                                        "Avatar headshot refresh failed; keeping presence update"
                                    );
                                }
                            }
                        }
                    }

                    tracing::debug!(
                        presences = presences.len(),
                        headshots = fetched_headshots.len(),
                        cache_len = state.avatar_cache.len(),
                        "Refreshed account presence"
                    );
                    vec![WorkerEvent::PresenceRefreshed {
                        presences,
                        headshots: fetched_headshots,
                        avatar_cache_len: state.avatar_cache.len(),
                        rate_limited_retry_ms: None,
                        error: None,
                        updated_at_unix: now_unix,
                    }]
                }
                Err(RobloxError::RateLimited { retry_after_ms }) => {
                    tracing::warn!(retry_after_ms, "Presence refresh rate-limited");
                    vec![WorkerEvent::PresenceRefreshed {
                        presences: Vec::new(),
                        headshots: Vec::new(),
                        avatar_cache_len: state.avatar_cache.len(),
                        rate_limited_retry_ms: Some(retry_after_ms),
                        error: Some(RobloxError::RateLimited { retry_after_ms }.to_string()),
                        updated_at_unix: now_unix,
                    }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Presence refresh failed");
                    vec![WorkerEvent::PresenceRefreshed {
                        presences: Vec::new(),
                        headshots: Vec::new(),
                        avatar_cache_len: state.avatar_cache.len(),
                        rate_limited_retry_ms: None,
                        error: Some(err.to_string()),
                        updated_at_unix: now_unix,
                    }]
                }
            }
        }
        WorkerCommand::SetMultiInstance { enabled } => {
            if !enabled {
                let had_guard = state.multi_instance_guard.take().is_some();
                if had_guard {
                    tracing::info!("Released ROBLOX_singletonMutex guard");
                }
                return vec![WorkerEvent::MultiInstanceStatusChanged {
                    status: MultiInstanceStatus::Disabled,
                }];
            }

            if state.multi_instance_guard.is_some() {
                return vec![WorkerEvent::MultiInstanceStatusChanged {
                    status: MultiInstanceStatus::Active,
                }];
            }

            match platform.acquire_mutex() {
                Ok(AcquireOutcome::Acquired(guard)) => {
                    state.multi_instance_guard = Some(guard);
                    tracing::info!("Acquired opt-in ROBLOX_singletonMutex guard");
                    vec![WorkerEvent::MultiInstanceStatusChanged {
                        status: MultiInstanceStatus::Active,
                    }]
                }
                Ok(AcquireOutcome::AlreadyHeld) => {
                    tracing::info!(
                        "Opt-in ROBLOX_singletonMutex already held (Roblox appears to be running)"
                    );
                    vec![WorkerEvent::MultiInstanceStatusChanged {
                        status: MultiInstanceStatus::AlreadyRunning,
                    }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Could not acquire ROBLOX_singletonMutex");
                    vec![WorkerEvent::MultiInstanceStatusChanged {
                        status: MultiInstanceStatus::Unavailable(err.to_string()),
                    }]
                }
            }
        }
        WorkerCommand::RefreshRobloxWindows => match platform.enumerate_roblox_windows() {
            Ok(windows) => vec![WorkerEvent::RobloxWindowsCounted {
                count: Some(windows.len()),
                error: None,
            }],
            Err(err) => vec![WorkerEvent::RobloxWindowsCounted {
                count: None,
                error: Some(err.to_string()),
            }],
        },
        WorkerCommand::TileRobloxWindows {
            monitor_point,
            layout,
            gap_px,
        } => {
            let clamped_gap = gap_px.clamp(0, 64);
            match platform.tile_windows(monitor_point, layout, clamped_gap) {
                Ok(report) => {
                    tracing::info!(
                        tiled_count = report.tiled_count,
                        ?layout,
                        gap_px = clamped_gap,
                        "Tiled visible Roblox windows"
                    );
                    vec![WorkerEvent::WindowsTiled {
                        tiled_count: report.tiled_count,
                        layout,
                        error: None,
                    }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, ?layout, "Window tiling failed");
                    vec![WorkerEvent::WindowsTiled {
                        tiled_count: 0,
                        layout,
                        error: Some(err.to_string()),
                    }]
                }
            }
        }
        WorkerCommand::MigrateToPassword { new_password } => {
            let Some(vault) = state.unlocked.as_mut() else {
                return vec![WorkerEvent::ModeMigrationFailed {
                    error: "Vault is locked.".to_owned(),
                }];
            };
            match vault.rewrap_with_password(&new_password) {
                Ok(()) => {
                    tracing::info!("Vault DEK re-wrapped with Master Password");
                    vec![WorkerEvent::ModeMigrated {
                        new_mode: ProtectorMode::Password,
                    }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Vault password migration failed");
                    vec![WorkerEvent::ModeMigrationFailed {
                        error: err.to_string(),
                    }]
                }
            }
        }
        WorkerCommand::MigrateToDpapi => {
            let Some(vault) = state.unlocked.as_mut() else {
                return vec![WorkerEvent::ModeMigrationFailed {
                    error: "Vault is locked.".to_owned(),
                }];
            };
            let Some(protector) = dpapi else {
                return vec![WorkerEvent::ModeMigrationFailed {
                    error: "Windows DPAPI is unavailable on this platform.".to_owned(),
                }];
            };
            match vault.rewrap_with_protector(protector) {
                Ok(()) => {
                    tracing::info!("Vault DEK re-wrapped with Windows DPAPI");
                    vec![WorkerEvent::ModeMigrated {
                        new_mode: ProtectorMode::Dpapi,
                    }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Vault DPAPI migration failed");
                    vec![WorkerEvent::ModeMigrationFailed {
                        error: err.to_string(),
                    }]
                }
            }
        }
        WorkerCommand::ExportBackup {
            path,
            payload,
            password,
        } => match VaultStore::export_backup(&path, &payload, &password) {
            Ok(()) => {
                tracing::info!(
                    accounts = payload.accounts.len(),
                    "Exported encrypted backup"
                );
                vec![WorkerEvent::BackupExported { path }]
            }
            Err(err) => {
                tracing::warn!(error = %err, "Backup export failed");
                vec![WorkerEvent::BackupExportFailed {
                    error: err.to_string(),
                }]
            }
        },
        WorkerCommand::ImportBackup {
            path,
            password,
            replace,
        } => match VaultStore::import_backup(&path, &password) {
            Ok(payload) => {
                tracing::info!(
                    accounts = payload.accounts.len(),
                    replace,
                    "Imported encrypted backup"
                );
                vec![WorkerEvent::BackupImported { payload, replace }]
            }
            Err(err) => {
                tracing::warn!(error = %err, "Backup import failed");
                vec![WorkerEvent::BackupImportFailed {
                    error: err.to_string(),
                }]
            }
        },
        WorkerCommand::RestoreBackupIntoNewVault {
            backup_path,
            backup_password,
            mode,
            vault_password,
        } => {
            let payload = match VaultStore::import_backup(&backup_path, &backup_password) {
                Ok(p) => p,
                Err(err) => {
                    tracing::warn!(error = %err, "Backup restore decryption failed");
                    return vec![WorkerEvent::BackupImportFailed {
                        error: err.to_string(),
                    }];
                }
            };
            let create_res = match mode {
                ProtectorMode::Dpapi => match dpapi {
                    Some(protector) => store.create_with_protector(&payload, protector),
                    None => Err(ram_crypto::CryptoError::KeyProtector(
                        ram_core::KeyProtectorError::Unavailable,
                    )),
                },
                ProtectorMode::Password => match vault_password.as_ref() {
                    Some(pw) => store.create_with_password(&payload, pw),
                    None => Err(ram_crypto::CryptoError::EmptyPassword),
                },
            };
            match create_res {
                Ok(vault) => {
                    tracing::info!(
                        mode = ?vault.mode(),
                        accounts = payload.accounts.len(),
                        "Restored vault from encrypted backup"
                    );
                    let active_mode = vault.mode();
                    state.sync_cookie_cache(&payload);
                    state.unlocked = Some(vault);
                    vec![WorkerEvent::VaultUnlocked {
                        mode: active_mode,
                        payload,
                    }]
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to write restored vault");
                    vec![WorkerEvent::BackupImportFailed {
                        error: err.to_string(),
                    }]
                }
            }
        }
        WorkerCommand::Shutdown => {
            state.shutdown();
            vec![WorkerEvent::ShutdownComplete]
        }
    }
}

fn launch_accounts_with_target<G, P: PlatformBackend>(
    accounts: Vec<LaunchAccountRef>,
    target: LaunchTarget,
    state: &mut WorkerState<G>,
    client: Option<&RobloxClient>,
    runtime: &tokio::runtime::Runtime,
    platform: &P,
) -> Vec<WorkerEvent> {
    let Some(roblox) = client else {
        let outcomes = accounts
            .into_iter()
            .map(|acct| LaunchOutcome {
                account_id: acct.account_id,
                user_id: acct.user_id,
                username: acct.username,
                result: Err("Roblox HTTP client is unavailable.".to_owned()),
            })
            .collect();
        return vec![WorkerEvent::LaunchFinished { outcomes }];
    };

    let mut outcomes = Vec::with_capacity(accounts.len());
    runtime.block_on(async {
        for acct in accounts {
            let Some(mut cookie) = state.cookie_cache.get(&acct.user_id).cloned() else {
                outcomes.push(LaunchOutcome {
                    account_id: acct.account_id,
                    user_id: acct.user_id,
                    username: acct.username,
                    result: Err(
                        "Account cookie is unavailable; unlock the vault and try again.".to_owned(),
                    ),
                });
                continue;
            };

            let ticket_res = roblox.fetch_auth_ticket(&cookie).await;
            cookie.clear();
            drop(cookie);

            let mut ticket = match ticket_res {
                Ok(t) => t,
                Err(err) => {
                    tracing::warn!(
                        user_id = acct.user_id,
                        error = %err,
                        "Auth ticket exchange failed"
                    );
                    outcomes.push(LaunchOutcome {
                        account_id: acct.account_id,
                        user_id: acct.user_id,
                        username: acct.username,
                        result: Err(err.to_string()),
                    });
                    continue;
                }
            };

            let tracker_id = state.next_browser_tracker_id(acct.user_id);
            let mut launch_uri = ram_roblox::build_launch_uri(&target, &ticket, tracker_id);
            ticket.clear();
            drop(ticket);

            let launch_res = platform.launch_uri(&launch_uri);
            launch_uri.clear();
            drop(launch_uri);

            match launch_res {
                Ok(()) => {
                    tracing::info!(
                        user_id = acct.user_id,
                        target = ?RedactedLaunchTarget(&target),
                        "Launched Roblox client"
                    );
                    outcomes.push(LaunchOutcome {
                        account_id: acct.account_id,
                        user_id: acct.user_id,
                        username: acct.username,
                        result: Ok(()),
                    });
                }
                Err(err) => {
                    tracing::warn!(
                        user_id = acct.user_id,
                        error = %err,
                        "Failed to launch Roblox URI"
                    );
                    outcomes.push(LaunchOutcome {
                        account_id: acct.account_id,
                        user_id: acct.user_id,
                        username: acct.username,
                        result: Err(err.to_string()),
                    });
                }
            }
        }
    });

    vec![WorkerEvent::LaunchFinished { outcomes }]
}
