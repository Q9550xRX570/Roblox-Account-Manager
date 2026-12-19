//! Windows DPAPI key protection implementing [`ram_core::KeyProtector`].

use ram_core::{KeyProtector, KeyProtectorError, ProtectorMode};
use zeroize::Zeroizing;

use crate::error::PlatformError;

const DEFAULT_DESCRIPTION: &str = "Roblox Account Manager Vault";

/// Per-user Windows DPAPI wrapper implementing [`KeyProtector`].
///
/// Uses `CRYPTPROTECT_UI_FORBIDDEN` so background operations never display OS prompts.
/// On non-Windows targets, all operations return [`PlatformError::UnsupportedOnOs`]
/// (mapped to [`KeyProtectorError::Unavailable`]).
#[derive(Debug, Clone)]
pub struct DpapiKeyProtector {
    description: String,
}

impl Default for DpapiKeyProtector {
    fn default() -> Self {
        Self::new()
    }
}

impl DpapiKeyProtector {
    /// Create a DPAPI key protector with the default vault description.
    pub fn new() -> Self {
        Self {
            description: DEFAULT_DESCRIPTION.to_owned(),
        }
    }

    /// Create a DPAPI key protector with a custom non-secret description string.
    pub fn with_description(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
        }
    }

    /// Encrypt arbitrary plaintext bytes for the current Windows user, bound to `entropy`.
    pub fn protect(&self, plaintext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, PlatformError> {
        #[cfg(windows)]
        {
            win::protect(plaintext, entropy, &self.description)
        }
        #[cfg(not(windows))]
        {
            let _ = &self.description;
            crate::stub::dpapi_protect(plaintext, entropy)
        }
    }

    /// Decrypt DPAPI-protected bytes for the current Windows user, verifying `entropy`.
    pub fn unprotect(
        &self,
        ciphertext: &[u8],
        entropy: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        #[cfg(windows)]
        {
            win::unprotect(ciphertext, entropy)
        }
        #[cfg(not(windows))]
        {
            crate::stub::dpapi_unprotect(ciphertext, entropy)
        }
    }
}

impl KeyProtector for DpapiKeyProtector {
    fn mode_id(&self) -> ProtectorMode {
        ProtectorMode::Dpapi
    }

    fn wrap_dek(&self, dek: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, KeyProtectorError> {
        self.protect(dek, aad).map_err(Into::into)
    }

    fn unwrap_dek(
        &self,
        wrapped: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, KeyProtectorError> {
        let plaintext = self.unprotect(wrapped, aad)?;
        if plaintext.len() != 32 {
            return Err(KeyProtectorError::Failed(
                "unwrapped DPAPI DEK has unexpected length".to_owned(),
            ));
        }
        let mut dek = Zeroizing::new([0u8; 32]);
        dek.copy_from_slice(&plaintext);
        Ok(dek)
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::ptr;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use zeroize::{Zeroize, Zeroizing};

    use crate::error::{PlatformError, encode_wide_nul_zeroizing, last_os_error_code};

    /// RAII guard for buffers allocated by DPAPI that must be freed via `LocalFree`.
    struct LocalFreeGuard {
        ptr: *mut u8,
        len: usize,
        zeroize_on_drop: bool,
    }

    impl LocalFreeGuard {
        fn new(blob: CRYPT_INTEGER_BLOB, zeroize_on_drop: bool) -> Self {
            Self {
                ptr: blob.pbData,
                len: blob.cbData as usize,
                zeroize_on_drop,
            }
        }

        fn as_slice(&self) -> &[u8] {
            if self.ptr.is_null() || self.len == 0 {
                return &[];
            }
            // SAFETY: `self.ptr` and `self.len` come directly from a successful DPAPI output
            // blob and remain uniquely owned by this guard until `Drop` runs `LocalFree`.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }

    impl Drop for LocalFreeGuard {
        fn drop(&mut self) {
            if self.ptr.is_null() {
                return;
            }
            if self.zeroize_on_drop && self.len > 0 {
                // SAFETY: `self.ptr` points to a writable DPAPI-allocated buffer of `self.len`
                // bytes owned exclusively by this guard. Zeroize before releasing to the OS heap.
                unsafe {
                    let slice = std::slice::from_raw_parts_mut(self.ptr, self.len);
                    slice.zeroize();
                }
            }
            // SAFETY: `self.ptr` was allocated by Windows DPAPI (`LocalAlloc` contract) and is
            // freed exactly once here when the guard drops.
            unsafe {
                LocalFree(self.ptr.cast::<c_void>());
            }
            self.ptr = ptr::null_mut();
            self.len = 0;
        }
    }

    fn make_input_blob(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB, PlatformError> {
        let len = u32::try_from(data.len()).map_err(|_| PlatformError::DpapiFailed {
            operation: "input length overflow",
            code: None,
        })?;
        Ok(CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: if data.is_empty() {
                ptr::null_mut()
            } else {
                // DPAPI APIs take `*mut u8` in `CRYPT_INTEGER_BLOB` even for read-only input.
                data.as_ptr().cast_mut()
            },
        })
    }

    pub(crate) fn protect(
        plaintext: &[u8],
        entropy: &[u8],
        description: &str,
    ) -> Result<Vec<u8>, PlatformError> {
        let input_blob = make_input_blob(plaintext)?;
        let entropy_blob = make_input_blob(entropy)?;
        let entropy_ptr = if entropy.is_empty() {
            ptr::null()
        } else {
            &entropy_blob
        };
        let wide_desc = encode_wide_nul_zeroizing(description);
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        // SAFETY: All input pointers (`input_blob`, `entropy_ptr`, `wide_desc`) remain valid for
        // the duration of the call, `input_blob`/`entropy_blob` are not mutated by DPAPI, and
        // `out_blob` is immediately wrapped in `LocalFreeGuard` when the call succeeds.
        let ok = unsafe {
            CryptProtectData(
                &input_blob,
                wide_desc.as_ptr(),
                entropy_ptr,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(PlatformError::DpapiFailed {
                operation: "CryptProtectData",
                code: last_os_error_code(),
            });
        }

        let guard = LocalFreeGuard::new(out_blob, false);
        Ok(guard.as_slice().to_vec())
    }

    pub(crate) fn unprotect(
        ciphertext: &[u8],
        entropy: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        let input_blob = make_input_blob(ciphertext)?;
        let entropy_blob = make_input_blob(entropy)?;
        let entropy_ptr = if entropy.is_empty() {
            ptr::null()
        } else {
            &entropy_blob
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        // SAFETY: `input_blob` and `entropy_ptr` remain valid for the duration of the call and
        // are read-only. On success, `out_blob` is owned by `LocalFreeGuard`, which zeroizes the
        // decrypted buffer before calling `LocalFree`.
        let ok = unsafe {
            CryptUnprotectData(
                &input_blob,
                ptr::null_mut(),
                entropy_ptr,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(PlatformError::DpapiFailed {
                operation: "CryptUnprotectData",
                code: last_os_error_code(),
            });
        }

        let guard = LocalFreeGuard::new(out_blob, true);
        Ok(Zeroizing::new(guard.as_slice().to_vec()))
    }
}
