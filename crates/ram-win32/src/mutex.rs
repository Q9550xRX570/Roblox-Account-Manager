//! Opt-in named-mutex guard for Roblox multi-instance launching.
//!
//! Only holds the benign user-mode named mutex `ROBLOX_singletonMutex` via `CreateMutexW`
//! before Roblox starts. Never inspects or modifies any running Roblox process.

use crate::error::PlatformError;

/// Standard Windows mutex name checked by Roblox Player at startup.
pub const ROBLOX_SINGLETON_MUTEX: &str = "ROBLOX_singletonMutex";

/// Outcome of attempting to acquire a named singleton mutex.
#[derive(Debug)]
pub enum MutexAcquireResult {
    /// Current thread created and owns the mutex until the guard is dropped.
    Acquired(MultiInstanceGuard),
    /// Another process already holds the mutex (for example, Roblox is already running).
    AlreadyHeld,
}

/// RAII owner of a Windows named mutex (`ReleaseMutex` + `CloseHandle` on drop).
///
/// Intentionally `!Send` and `!Sync` because Win32 mutex ownership is thread-affine:
/// `ReleaseMutex` must execute on the same thread that acquired ownership.
#[derive(Debug)]
pub struct MultiInstanceGuard {
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
    #[cfg(not(windows))]
    _not_send: std::marker::PhantomData<*mut ()>,
    name: String,
}

impl MultiInstanceGuard {
    /// Attempt to acquire [`ROBLOX_SINGLETON_MUTEX`].
    pub fn acquire_roblox_singleton() -> Result<MutexAcquireResult, PlatformError> {
        Self::acquire_named(ROBLOX_SINGLETON_MUTEX)
    }

    /// Attempt to acquire a named mutex (useful for isolated integration tests).
    pub fn acquire_named(name: &str) -> Result<MutexAcquireResult, PlatformError> {
        if name.is_empty() || name.contains('\0') {
            return Err(PlatformError::MutexFailed {
                operation: "invalid mutex name",
                code: None,
            });
        }
        #[cfg(windows)]
        {
            win::acquire(name)
        }
        #[cfg(not(windows))]
        {
            crate::stub::acquire_mutex(name)
        }
    }

    /// Return the mutex name associated with this guard.
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(windows)]
impl Drop for MultiInstanceGuard {
    fn drop(&mut self) {
        if self.handle.is_null() {
            return;
        }
        // SAFETY: `self.handle` is a valid mutex handle owned by this thread (`bInitialOwner = 1`
        // and `ERROR_ALREADY_EXISTS` was not returned on creation). Release ownership before
        // closing the handle so waiting threads do not observe an abandoned mutex.
        unsafe {
            windows_sys::Win32::System::Threading::ReleaseMutex(self.handle);
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
        self.handle = std::ptr::null_mut();
    }
}

#[cfg(windows)]
mod win {
    use std::ptr;

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    use crate::error::{PlatformError, encode_wide_nul_zeroizing, last_os_error_code};
    use crate::mutex::{MultiInstanceGuard, MutexAcquireResult};

    pub(crate) fn acquire(name: &str) -> Result<MutexAcquireResult, PlatformError> {
        let wide_name = encode_wide_nul_zeroizing(name);

        // SAFETY: `wide_name` is a valid NUL-terminated UTF-16 string that outlives the call,
        // and `lpMutexAttributes` is null for default security attributes.
        let handle = unsafe { CreateMutexW(ptr::null(), 1, wide_name.as_ptr()) };
        if handle.is_null() {
            return Err(PlatformError::MutexFailed {
                operation: "CreateMutexW",
                code: last_os_error_code(),
            });
        }

        // Read the last error immediately before calling any other Win32 function.
        let last_err = last_os_error_code();
        if last_err == Some(ERROR_ALREADY_EXISTS as i32) {
            // SAFETY: When `ERROR_ALREADY_EXISTS` is returned, this thread does NOT own the mutex,
            // so we must only close the duplicated handle without calling `ReleaseMutex`.
            unsafe {
                CloseHandle(handle);
            }
            return Ok(MutexAcquireResult::AlreadyHeld);
        }

        Ok(MutexAcquireResult::Acquired(MultiInstanceGuard {
            handle,
            name: name.to_owned(),
        }))
    }
}
