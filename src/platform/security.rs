//! Administrator rights, signatures of programs and locks other programs respect.

#[cfg(test)]
pub use super::fake::{
    FileLock, NamedMutex, TrustedProgram, is_admin, restart_as_admin, signer_of,
};
#[cfg(not(test))]
pub use super::system::{
    FileLock, NamedMutex, TrustedProgram, is_admin, restart_as_admin, signer_of,
};
