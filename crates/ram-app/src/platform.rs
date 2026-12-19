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

/// Browser mode for opening the official Roblox login page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserKind {
    Default,
    Chrome,
    Firefox,
}

/// Official Roblox games discovery URL opened when clicking the Place ID search icon.
pub const ROBLOX_DISCOVER_URL: &str = "https://www.roblox.com/discover";

/// Open the official Roblox login page in the user's default system browser.
///
/// The app never extracts or scrapes cookies from external browsers.
pub fn open_roblox_login_browser() -> Result<(), String> {
    open_official_url(ROBLOX_LOGIN_URL)
}

/// Open the official Roblox Discover page in the user's default system browser.
pub fn open_roblox_discover() -> Result<(), String> {
    open_official_url(ROBLOX_DISCOVER_URL)
}

fn open_official_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let status = Command::new("explorer.exe").arg(url).spawn();

    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(url).spawn();

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = Command::new("xdg-open").arg(url).spawn();

    match status {
        Ok(_child) => Ok(()),
        Err(err) => Err(format!("Could not open default browser: {err}")),
    }
}

/// Open Roblox login in either the default browser or an **isolated** Chrome/Firefox profile.
///
/// Isolated profiles live under `<data_dir>/browser-profiles/<browser>-<timestamp>` and never
/// read, modify, delete, or contact your main browser profile or its cookies.
pub fn open_browser_login(kind: BrowserKind, data_dir: &Path) -> Result<String, String> {
    match kind {
        BrowserKind::Default => {
            open_roblox_login_browser()?;
            Ok("Opened Roblox login in your default browser.".to_owned())
        }
        BrowserKind::Chrome => {
            let bin = find_chrome_executable().ok_or_else(|| {
                "Google Chrome was not found on this PC. Install Chrome or use the default browser."
                    .to_owned()
            })?;
            let profile_dir = create_isolated_profile_dir(data_dir, "chrome")?;
            let mut arg = std::ffi::OsString::from("--user-data-dir=");
            arg.push(&profile_dir);
            Command::new(&bin)
                .arg(arg)
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .arg("--new-window")
                .arg(ROBLOX_LOGIN_URL)
                .spawn()
                .map_err(|err| format!("Could not launch isolated Chrome: {err}"))?;
            Ok(format!(
                "Opened isolated Chrome profile (main Chrome untouched): {}",
                profile_dir.display()
            ))
        }
        BrowserKind::Firefox => {
            let bin = find_firefox_executable().ok_or_else(|| {
                "Mozilla Firefox was not found on this PC. Install Firefox or use the default browser."
                    .to_owned()
            })?;
            let profile_dir = create_isolated_profile_dir(data_dir, "firefox")?;
            Command::new(&bin)
                .arg("-no-remote")
                .arg("-profile")
                .arg(&profile_dir)
                .arg("-new-window")
                .arg(ROBLOX_LOGIN_URL)
                .spawn()
                .map_err(|err| format!("Could not launch isolated Firefox: {err}"))?;
            Ok(format!(
                "Opened isolated Firefox profile (main Firefox untouched): {}",
                profile_dir.display()
            ))
        }
    }
}

fn create_isolated_profile_dir(data_dir: &Path, browser: &str) -> Result<PathBuf, String> {
    let ts = now_unix_secs();
    let dir = data_dir
        .join("browser-profiles")
        .join(format!("{browser}-{ts}"));
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Could not create isolated browser profile folder: {err}"))?;
    Ok(dir)
}

fn find_chrome_executable() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(env_key) {
                candidates.push(
                    PathBuf::from(base)
                        .join("Google")
                        .join("Chrome")
                        .join("Application")
                        .join("chrome.exe"),
                );
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }
    #[cfg(target_os = "macos")]
    {
        let p = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        p.is_file().then_some(p)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for name in ["google-chrome", "chromium", "chromium-browser"] {
            if let Ok(out) = Command::new("which").arg(name).output()
                && out.status.success()
            {
                let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !path.is_empty() {
                    return Some(PathBuf::from(path));
                }
            }
        }
        None
    }
}

fn find_firefox_executable() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(env_key) {
                candidates.push(
                    PathBuf::from(base)
                        .join("Mozilla Firefox")
                        .join("firefox.exe"),
                );
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }
    #[cfg(target_os = "macos")]
    {
        let p = PathBuf::from("/Applications/Firefox.app/Contents/MacOS/firefox");
        p.is_file().then_some(p)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(out) = Command::new("which").arg("firefox").output()
            && out.status.success()
        {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !path.is_empty() {
                return Some(PathBuf::from(path));
            }
        }
        None
    }
}

/// Launch the Roblox client home screen using the allowlisted `roblox://` URI scheme.
pub fn launch_roblox_home() -> Result<(), String> {
    let uri = ram_core::SecretString::new("roblox://".to_owned());
    ram_win32::launch_roblox_uri(&uri).map_err(|err| format!("Could not launch Roblox Home: {err}"))
}
