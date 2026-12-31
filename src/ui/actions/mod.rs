//! What the buttons and menus do.

mod accounts;
mod auto_rejoin;
mod bitwarden;
mod browsers;
mod clients;
mod data;
mod general;
mod launching;
mod multi_roblox;
mod notices;
mod presets;
mod roblox;
mod schedule;
mod services;
mod themes;
pub mod tray;

use std::path::PathBuf;

use crate::core::Failure;
use crate::platform::files::{self, FileRequest};
use crate::ui::app::{App, Core};

impl Core {
    /// Lets the user pick a file or folder in the window of the system.
    pub fn choose_file(&mut self, request: FileRequest, done: impl FnOnce(&mut App, PathBuf) + Send + 'static) {
        let owner = files::owner();
        self.tasks.run(
            "file window",
            move || files::choose(&request, owner),
            |app, path| {
                if let Some(path) = path {
                    done(app, path);
                }
            },
        );
    }
}

/// The text of a failure without a window that shows its code.
pub(crate) fn save_failed(code: &str, title: &str, error: impl std::fmt::Display) -> Failure {
    Failure::new(code, title, "Check that the application data folder is writable and try again.")
        .detail(error.to_string())
}
