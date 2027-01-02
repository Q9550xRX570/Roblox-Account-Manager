//! What the buttons and menus do.

mod accounts;
mod auto_rejoin;
mod bitwarden;
mod browsers;
mod clients;
mod data;
mod favorites;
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
use crate::core::language::shown;
use crate::platform::files::{self, FileRequest};
use crate::say;
use crate::ui::app::{App, Core};
use crate::ui::dialogs::{Friends, PrivateServers, SameServerProgress, Update};

impl Core {
    /// Lets the user pick a file or folder in the window of the system.
    pub fn choose_file(&mut self, mut request: FileRequest, done: impl FnOnce(&mut App, PathBuf) + Send + 'static) {
        let owner = files::owner();
        request.title = shown(&request.title).into_owned();
        for (name, _) in &mut request.filters {
            *name = shown(name).into_owned();
        }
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

impl App {
    /// Work in the background has ended without a result. Whatever waits for it can be used again, the crash report says
    /// what happened.
    pub fn task_failed(&mut self, task: &str) {
        say!("[ERROR] The work \"{task}\" has ended because of an error in the program.");
        match task {
            "encryption" => self.core.encrypting = false,
            // It looks again by itself, a message every few seconds helps nobody.
            "clients" => return self.pages.clients.set(Vec::new()),
            "theme" => self.pages.settings.themes.busy = false,
            "roblox settings" => self.pages.settings.roblox.editor.release(),
            "update check" => self.pages.settings.general.checking = false,
            "shortcut" => {
                self.pages.settings.general.start_menu.busy = false;
                self.pages.settings.general.startup.busy = false;
            }
            "chromium-download" => self.pages.settings.misc.download = None,
            "download handle64" => self.pages.multi_roblox.downloading = false,
            "start multi roblox" | "stop multi roblox" => {
                (self.pages.multi_roblox.busy, self.pages.multi_roblox.attempt) = (false, None);
            }
            "same server" => self.core.dialogs.close::<SameServerProgress>(),
            "friends" => self.core.dialogs.close::<Friends>(),
            "private servers" | "private server link" => self.core.dialogs.close::<PrivateServers>(),
            "update" => self.core.dialogs.close::<Update>(),
            _ => {}
        }
        let text = "An error in the program has ended this work. You can try it again, the Console has more about it.";
        self.core.show_error("Something Went Wrong", text);
    }
}

/// The text of a failure without a window that shows its code.
pub(crate) fn save_failed(code: &str, title: &str, error: impl std::fmt::Display) -> Failure {
    Failure::new(code, title, "Check that the application data folder is writable and try again.")
        .detail(error.to_string())
}
