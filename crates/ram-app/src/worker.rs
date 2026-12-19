//! Non-blocking background worker owning the unlocked vault handle and async Roblox client.
//!
//! Security & UX invariants:
//! - The `UnlockedVault` (and its 32-byte DEK) lives exclusively inside this worker thread and is
//!   dropped/zeroized immediately on lock or shutdown.
//! - Disk I/O, `Argon2id` key derivation, and `reqwest` HTTPS calls never block the `eframe` UI thread.
//! - Neither commands nor events format or log raw cookies, passwords, or keys.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use ram_core::{KeyProtector, ProtectorMode, SecretString, Tag, VaultPayload};
use ram_crypto::{UnlockedVault, VaultStore};
use ram_roblox::{AuthenticatedUser, RobloxClient};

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
        }
    }
}

/// Handle owned by the UI thread to send commands and poll non-blocking events.
pub struct WorkerHandle {
    tx: Sender<WorkerCommand>,
    rx: Receiver<WorkerEvent>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    /// Spawn the background worker thread using a single-threaded Tokio runtime.
    pub fn spawn(
        vault_path: PathBuf,
        dpapi_protector: Option<Arc<dyn KeyProtector>>,
        roblox_client: Option<RobloxClient>,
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

                let mut unlocked: Option<UnlockedVault> = None;

                while let Ok(cmd) = cmd_rx.recv() {
                    let is_shutdown = matches!(cmd, WorkerCommand::Shutdown);
                    let events = handle_command(
                        cmd,
                        &store,
                        dpapi_protector.as_deref(),
                        client.as_ref(),
                        &mut unlocked,
                        &runtime,
                    );
                    for event in events {
                        if evt_tx.send(event).is_err() {
                            if let Some(vault) = unlocked.take() {
                                vault.lock();
                            }
                            return;
                        }
                        on_event();
                    }
                    if is_shutdown {
                        break;
                    }
                }

                if let Some(vault) = unlocked.take() {
                    vault.lock();
                }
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

fn handle_command(
    cmd: WorkerCommand,
    store: &VaultStore,
    dpapi: Option<&dyn KeyProtector>,
    client: Option<&RobloxClient>,
    unlocked: &mut Option<UnlockedVault>,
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
                    *unlocked = Some(vault);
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
                    *unlocked = Some(vault);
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
            if let Some(vault) = unlocked.take() {
                vault.lock();
                tracing::info!("Vault locked and DEK zeroized");
            }
            Vec::new()
        }
        WorkerCommand::SavePayload { payload } => {
            let Some(vault) = unlocked.as_mut() else {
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
        WorkerCommand::MigrateToPassword { new_password } => {
            let Some(vault) = unlocked.as_mut() else {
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
            let Some(vault) = unlocked.as_mut() else {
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
                    *unlocked = Some(vault);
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
            if let Some(vault) = unlocked.take() {
                vault.lock();
                tracing::info!("Worker shutting down; vault DEK zeroized");
            }
            Vec::new()
        }
    }
}
