//! Everything that talks to the operating system directly. The program is made for
//! Windows, other systems get enough to develop and test on.

pub mod files;
pub mod process;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
pub use other::*;
