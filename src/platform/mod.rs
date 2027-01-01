//! Everything that talks to the operating system directly. The program is made for
//! Windows, other systems get enough to develop and test on.

#[cfg(test)]
pub mod fake;
pub mod files;
pub mod graphics;
pub mod keys;
pub mod network;
pub mod process;
pub mod screen;
pub mod security;
pub mod tray;

#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(not(windows), path = "other/mod.rs")]
mod system;
pub use system::{
    Instance, Videos, active_window, choose_file, copy_secret, hide_console, machine, native_error, open_link,
    protect, set_program_id, shows_animations, system_name, text_smoothing, unprotect,
};
