//! Redacted error types for Win32 platform operations.

use ram_core::KeyProtectorError;
use thiserror::Error;

/// Errors returned by `ram-win32` platform operations.
///
/// Error messages intentionally never embed cookies, auth tickets, raw DEKs,
/// DPAPI plaintext, or full launch URIs.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlatformError {
    /// Requested Win32 operation is unavailable on non-Windows targets.
    #[error("this Windows platform operation is unsupported on the current operating system")]
    UnsupportedOnOs,

    /// A launch URI failed strict scheme/content validation before invoking `ShellExecuteW`.
    #[error("invalid Roblox launch URI: {reason}")]
    InvalidLaunchUri { reason: &'static str },

    /// A DPAPI call failed or returned malformed output.
    #[error("DPAPI {operation} failed (os error {code:?})")]
    DpapiFailed {
        operation: &'static str,
        code: Option<i32>,
    },

    /// A named mutex call failed unexpectedly.
    #[error("mutex {operation} failed (os error {code:?})")]
    MutexFailed {
        operation: &'static str,
        code: Option<i32>,
    },

    /// Window enumeration via `EnumWindows` failed.
    #[error("window enumeration failed (os error {code:?})")]
    WindowEnumFailed { code: Option<i32> },

    /// Monitor work-area lookup failed.
    #[error("failed to resolve monitor work area")]
    MonitorLookupFailed,

    /// Repositioning a window via `SetWindowPos` failed.
    #[error("failed to reposition window (os error {code:?})")]
    SetWindowPosFailed { hwnd: isize, code: Option<i32> },

    /// `ShellExecuteW` returned an error code (`<= 32`).
    #[error("ShellExecuteW failed with code {code}")]
    LaunchFailed { code: isize },
}

impl From<PlatformError> for KeyProtectorError {
    fn from(err: PlatformError) -> Self {
        match err {
            PlatformError::UnsupportedOnOs => Self::Unavailable,
            other => Self::Failed(other.to_string()),
        }
    }
}

/// Read the thread's last Win32 error code without referencing extra FFI bindings.
#[cfg(windows)]
pub(crate) fn last_os_error_code() -> Option<i32> {
    std::io::Error::last_os_error().raw_os_error()
}

/// Encode a UTF-8 string as a NUL-terminated UTF-16 buffer that zeroizes on drop.
#[cfg(windows)]
pub(crate) fn encode_wide_nul_zeroizing(value: &str) -> zeroize::Zeroizing<Vec<u16>> {
    let mut wide = Vec::with_capacity(value.len().saturating_add(1));
    wide.extend(value.encode_utf16());
    wide.push(0);
    zeroize::Zeroizing::new(wide)
}
