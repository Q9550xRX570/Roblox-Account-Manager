//! Strict-allowlist Win32 integration (DPAPI, opt-in mutex, window tiling, URI launch)
//! with `#[cfg(not(windows))]` stubs for cross-platform compilation and testing.

/// Placeholder crate marker until Milestone 3 Win32 implementations land.
pub const CRATE_NAME: &str = "ram-win32";
/// Linked core crate identifier (keeps workspace dependency graph active).
pub const CORE_CRATE: &str = ram_core::CRATE_NAME;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke() {
        assert_eq!(CRATE_NAME, "ram-win32");
        assert_eq!(ram_core::CRATE_NAME, "ram-core");
    }
}
