//! Strict-scheme Roblox URI launcher using `ShellExecuteW`.

use ram_core::SecretString;

use crate::error::PlatformError;

/// Exact URI prefixes permitted by [`launch_roblox_uri`].
pub const ALLOWED_LAUNCH_SCHEMES: &[&str] = &["roblox-player:", "roblox://"];

/// Validate that `uri` strictly starts with `roblox-player:` or `roblox://`
/// and contains no leading/trailing whitespace or ASCII control characters.
pub fn validate_roblox_launch_uri(uri: &str) -> Result<(), PlatformError> {
    if uri.is_empty() {
        return Err(PlatformError::InvalidLaunchUri {
            reason: "URI must not be empty",
        });
    }
    if uri != uri.trim() {
        return Err(PlatformError::InvalidLaunchUri {
            reason: "URI must not have leading or trailing whitespace",
        });
    }
    if uri.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(PlatformError::InvalidLaunchUri {
            reason: "URI must not contain control characters or NUL bytes",
        });
    }

    let matched_prefix = ALLOWED_LAUNCH_SCHEMES.iter().find(|prefix| {
        uri.as_bytes()
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
    });

    let Some(prefix) = matched_prefix else {
        return Err(PlatformError::InvalidLaunchUri {
            reason: "URI scheme must be roblox-player: or roblox://",
        });
    };

    if uri.len() <= prefix.len() {
        return Err(PlatformError::InvalidLaunchUri {
            reason: "URI body after scheme prefix must not be empty",
        });
    }

    Ok(())
}

/// Validate `uri` and invoke `ShellExecuteW` with the `open` verb on Windows.
///
/// Validation runs unconditionally on all platforms so invalid schemes always return
/// [`PlatformError::InvalidLaunchUri`] before reaching platform dispatch.
pub fn launch_roblox_uri(uri: &SecretString) -> Result<(), PlatformError> {
    let raw = uri.expose_secret();
    validate_roblox_launch_uri(raw)?;

    #[cfg(windows)]
    {
        win::launch_validated_uri(raw)
    }
    #[cfg(not(windows))]
    {
        crate::stub::launch_validated_uri(raw)
    }
}

#[cfg(windows)]
mod win {
    use std::ptr;

    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::error::{PlatformError, encode_wide_nul_zeroizing};

    pub(crate) fn launch_validated_uri(uri: &str) -> Result<(), PlatformError> {
        let verb = encode_wide_nul_zeroizing("open");
        // Zeroize the UTF-16 copy immediately on drop because launch URIs contain auth tickets.
        let wide_uri = encode_wide_nul_zeroizing(uri);

        // SAFETY: `verb` and `wide_uri` are valid NUL-terminated UTF-16 strings that remain live
        // for the call; `validate_roblox_launch_uri` guarantees `uri` starts with `roblox-player:`
        // or `roblox://` and contains no embedded NUL bytes.
        let result = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                verb.as_ptr(),
                wide_uri.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result as isize;
        // Per Win32 documentation, values <= 32 indicate failure.
        if code <= 32 {
            return Err(PlatformError::LaunchFailed { code });
        }
        Ok(())
    }
}
