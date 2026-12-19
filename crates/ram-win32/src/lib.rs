//! Strict-allowlist Win32 integration (DPAPI, opt-in mutex, window tiling, URI launch)
//! with `#[cfg(not(windows))]` stubs for cross-platform compilation and testing.

pub mod dpapi;
pub mod error;
pub mod launch;
pub mod mutex;
#[cfg(not(windows))]
mod stub;
pub mod windows;

/// Crate identifier retained for workspace smoke checks.
pub const CRATE_NAME: &str = "ram-win32";
/// Linked core crate identifier (keeps workspace dependency graph active).
pub const CORE_CRATE: &str = ram_core::CRATE_NAME;

pub use dpapi::DpapiKeyProtector;
pub use error::PlatformError;
pub use launch::{ALLOWED_LAUNCH_SCHEMES, launch_roblox_uri, validate_roblox_launch_uri};
pub use mutex::{MultiInstanceGuard, MutexAcquireResult, ROBLOX_SINGLETON_MUTEX};
pub use windows::{
    MonitorInfo, TileReport, WindowInfo, apply_window_rect, enumerate_roblox_windows,
    is_roblox_window, monitor_info_at_point, primary_monitor_info, tile_roblox_windows,
    tile_roblox_windows_on_monitor, tile_roblox_windows_primary,
};
