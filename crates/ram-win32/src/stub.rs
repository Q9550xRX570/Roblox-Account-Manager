//! Explicit `#[cfg(not(windows))]` stubs so the workspace builds and tests cleanly on Linux.

use ram_core::{Rect, TileLayout};
use zeroize::Zeroizing;

use crate::error::PlatformError;
use crate::mutex::MutexAcquireResult;
use crate::windows::{MonitorInfo, TileReport, WindowInfo};

pub(crate) fn dpapi_protect(_plaintext: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn dpapi_unprotect(
    _ciphertext: &[u8],
    _entropy: &[u8],
) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn acquire_mutex(_name: &str) -> Result<MutexAcquireResult, PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn enumerate_roblox_windows() -> Result<Vec<WindowInfo>, PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn monitor_info_at_point(_x: i32, _y: i32) -> Result<MonitorInfo, PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn apply_window_rect(_hwnd: isize, _rect: Rect) -> Result<(), PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn tile_roblox_windows(
    _monitor: MonitorInfo,
    _layout: TileLayout,
    _gap: i32,
) -> Result<TileReport, PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}

pub(crate) fn launch_validated_uri(_uri: &str) -> Result<(), PlatformError> {
    Err(PlatformError::UnsupportedOnOs)
}
