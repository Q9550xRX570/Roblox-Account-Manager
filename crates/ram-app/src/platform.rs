//! Platform helpers for `ram-app`: data directory resolution, DPAPI hook, and folder reveal.
//!
//! No `unsafe` code and no forbidden Win32 symbols live here. Once Milestone 3 (`ram-win32`)
//! lands its `DpapiKeyProtector`, [`default_dpapi_protector`] will wire it in directly.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ram_core::{KeyProtector, KeyProtectorError, ProtectorMode};
use zeroize::Zeroizing;

/// Directory name used for application data under the user's local app data folder.
#[cfg(windows)]
const APP_DIR_NAME: &str = "RobloxAccountManager";
#[cfg(not(windows))]
const APP_DIR_NAME: &str = "roblox-account-manager";

/// Default encrypted vault filename inside the data directory.
pub const VAULT_FILENAME: &str = "vault.ramv1";

/// Subdirectory inside the data directory used as the default backup export location.
pub const BACKUPS_DIR_NAME: &str = "backups";

/// Resolve the per-user data directory for vault storage without extra OS crate dependencies.
pub fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join(APP_DIR_NAME);
        }
        if let Some(roaming) = std::env::var_os("APPDATA")
            && !roaming.is_empty()
        {
            return PathBuf::from(roaming).join(APP_DIR_NAME);
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join(APP_DIR_NAME);
        }
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(APP_DIR_NAME);
        }
    }

    std::env::temp_dir().join(APP_DIR_NAME)
}

/// Default vault file path inside `data_dir`.
pub fn default_vault_path(data_dir: &Path) -> PathBuf {
    data_dir.join(VAULT_FILENAME)
}

/// Default backup directory inside `data_dir`.
pub fn default_backup_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(BACKUPS_DIR_NAME)
}

/// Suggested backup filename for a given Unix timestamp (seconds).
pub fn default_backup_filename(unix_secs: i64) -> String {
    format!("ram-backup-{unix_secs}.ramv1")
}

/// Current Unix timestamp in seconds, saturating to `0` if the clock precedes the epoch.
pub fn now_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Fallback [`KeyProtector`] used when Windows DPAPI is unavailable on this OS or build.
#[derive(Debug, Default)]
pub struct UnavailableKeyProtector;

impl KeyProtector for UnavailableKeyProtector {
    fn mode_id(&self) -> ProtectorMode {
        ProtectorMode::Dpapi
    }

    fn wrap_dek(&self, _dek: &[u8; 32], _aad: &[u8]) -> Result<Vec<u8>, KeyProtectorError> {
        Err(KeyProtectorError::Unavailable)
    }

    fn unwrap_dek(
        &self,
        _wrapped: &[u8],
        _aad: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, KeyProtectorError> {
        Err(KeyProtectorError::Unavailable)
    }
}

/// Return the platform DPAPI [`KeyProtector`] when running on Windows.
pub fn default_dpapi_protector() -> Option<Arc<dyn KeyProtector>> {
    #[cfg(windows)]
    {
        Some(Arc::new(ram_win32::DpapiKeyProtector::default()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Create `path` if needed and ask the OS file manager to reveal it.
pub fn reveal_data_folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|err| format!("Could not create data directory: {err}"))?;

    #[cfg(windows)]
    let status = Command::new("explorer.exe").arg(path).spawn();

    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(path).spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = Command::new("xdg-open").arg(path).spawn();

    match status {
        Ok(_child) => Ok(()),
        Err(err) => Err(format!("Could not open file manager: {err}")),
    }
}

/// Official Roblox web login URL opened in the user's default browser.
pub const ROBLOX_LOGIN_URL: &str = "https://www.roblox.com/login";

/// Open the official Roblox login page in the user's default system browser.
///
/// The app never extracts or scrapes cookies from external browsers.
pub fn open_roblox_login_browser() -> Result<(), String> {
    #[cfg(windows)]
    let status = Command::new("explorer.exe").arg(ROBLOX_LOGIN_URL).spawn();

    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(ROBLOX_LOGIN_URL).spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = Command::new("xdg-open").arg(ROBLOX_LOGIN_URL).spawn();

    match status {
        Ok(_child) => Ok(()),
        Err(err) => Err(format!("Could not open default browser: {err}")),
    }
}

/// Launch the Roblox client home screen using the allowlisted `roblox://` URI scheme.
pub fn launch_roblox_home() -> Result<(), String> {
    let uri = ram_core::SecretString::new("roblox://".to_owned());
    ram_win32::launch_roblox_uri(&uri).map_err(|err| format!("Could not launch Roblox Home: {err}"))
}
