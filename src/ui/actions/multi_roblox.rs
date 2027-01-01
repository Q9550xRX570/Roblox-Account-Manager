//! What the Multi Roblox page does.

use std::ffi::OsString;

use crate::core::{Stop, paths};
use crate::features::multi_roblox::{ENABLED, Method, Refusal};
use crate::features::{instance, start_request};
use crate::platform::process::close_roblox;
use crate::platform::{active_window, security};
use crate::ui::app::App;
use crate::ui::dialogs::Message;

const TITLE: &str = "Multi Roblox";

impl App {
    pub fn set_multi_roblox(&mut self, on: bool) {
        self.core.save_setting(ENABLED, on);
        self.update_multi_roblox();
    }

    pub fn set_multi_roblox_method(&mut self, method: Method) {
        let (key, value) = method.setting();
        self.core.save_setting(key, value);
        if method == Method::Handle64 && !security::is_admin() {
            return self.ask_to_restart_as_admin(|app| app.set_multi_roblox_method(Method::Default));
        }
        self.update_multi_roblox();
    }

    /// Starts or stops Multi Roblox until it is as the settings say, one step after the other.
    pub fn update_multi_roblox(&mut self) {
        let method = Method::load(&self.core.settings);
        let wanted = self.core.settings.flag(ENABLED, false).then_some(method);
        if let Some((method, stop)) = &self.pages.multi_roblox.attempt {
            // When it has ended, the next step follows.
            if Some(*method) != wanted {
                stop.stop();
            }
            return;
        }
        if self.pages.multi_roblox.busy || self.core.multi_roblox.running() == wanted {
            return;
        }
        let multi_roblox = self.core.multi_roblox.clone();
        let Some(method) = wanted else {
            self.pages.multi_roblox.busy = true;
            self.core.tasks.run("stop multi roblox", move || multi_roblox.stop(), |app, ()| {
                app.pages.multi_roblox.busy = false;
                app.update_multi_roblox();
            });
            return;
        };
        let (launcher, tasks, stop) = (self.core.launcher.clone(), self.core.tasks.clone(), Stop::new());
        self.pages.multi_roblox.attempt = Some((method, stop.clone()));
        let start = move || {
            multi_roblox.start_when_possible(method, &launcher, &stop, |refusal| {
                tasks.post(move |app| app.multi_roblox_waits(refusal));
            })
        };
        self.core.tasks.run("start multi roblox", start, |app, result| {
            app.pages.multi_roblox.attempt = None;
            app.pages.multi_roblox.waits_for = None;
            match result {
                None | Some(Ok(())) => app.update_multi_roblox(),
                Some(Err(Refusal::NeedsAdmin)) => {
                    app.pages.multi_roblox.busy = true;
                    app.ask_to_restart_as_admin(App::give_up_multi_roblox);
                }
                Some(Err(refusal)) => {
                    app.core.show_error(TITLE, refusal.message());
                    app.give_up_multi_roblox();
                }
            }
        });
    }

    /// Something that passes is in the way. The setting stays on.
    fn multi_roblox_waits(&mut self, refusal: Refusal) {
        let page = &mut self.pages.multi_roblox;
        let is_first = page.waits_for.is_none();
        page.waits_for = Some(refusal.clone());
        if is_first && refusal == Refusal::RobloxIsRunning {
            let text = "Roblox is already running.\n\n\
                Multi Roblox turns on by itself as soon as Roblox is closed.\n\
                Do you want to close all Roblox processes now?";
            self.core.open(Message::question(TITLE, text, false, App::close_roblox_for_multi_roblox));
        }
    }

    fn close_roblox_for_multi_roblox(&mut self) {
        // The clients that run by now can be the ones it was started for.
        if self.pages.multi_roblox.waits_for != Some(Refusal::RobloxIsRunning) {
            return;
        }
        self.core.tasks.run("close roblox", close_roblox, |app, result| {
            if let Err(failure) = result {
                app.core.show_failure(&failure);
            }
        });
    }

    /// Ends waiting because the program ends.
    pub fn leave_multi_roblox(&mut self) {
        if let Some((_, stop)) = &self.pages.multi_roblox.attempt {
            stop.stop();
        }
        self.core.multi_roblox.stop();
    }

    fn give_up_multi_roblox(&mut self) {
        self.pages.multi_roblox.busy = false;
        self.set_multi_roblox(false);
    }

    /// Asks to start the program again with more rights. `otherwise` runs when it goes on without.
    fn ask_to_restart_as_admin(&mut self, otherwise: fn(&mut App)) {
        let text = "The program is not running as administrator.\n\n\
            Handle64 mode requires administrator privileges.\n\n\
            Do you want to relaunch the app as administrator?";
        let question = Message::question("Administrator Required", text, true, move |app| {
            let (mut arguments, _) = paths::take_data_dir_argument(std::env::args_os().skip(1));
            // The preset of the shortcut was started already.
            start_request::take_argument(&mut arguments);
            let folder = app.core.data_dir.clone().into_os_string();
            let arguments: Vec<String> = arguments
                .into_iter()
                .chain([OsString::from(instance::RESTARTED), OsString::from("--data-dir"), folder])
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            let owner = active_window();
            let restart = move || security::restart_as_admin(owner, &arguments);
            app.core.tasks.run("restart", restart, move |app, result| match result {
                Ok(()) => app.quit(),
                Err(error) => {
                    app.core.show_error("Error", format!("Failed to restart as administrator:\n{error}"));
                    otherwise(app);
                }
            });
        });
        self.core.open(question.otherwise(otherwise));
    }

    pub fn download_handle64(&mut self) {
        self.pages.multi_roblox.downloading = true;
        let multi_roblox = self.core.multi_roblox.clone();
        self.core.tasks.run("download handle64", move || multi_roblox.download_tool(), |app, _| {
            app.pages.multi_roblox.downloading = false;
            app.pages.multi_roblox.has_tool = app.core.multi_roblox.tool().is_some();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Settings;
    use crate::platform::fake::World;
    use crate::ui::headless::testing::stage;
    use crate::ui::window::WindowKey;

    #[test]
    fn it_stays_on_while_roblox_is_running() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        Settings::new(folder.path()).save(ENABLED, true).unwrap();
        // Roblox opened together with the computer, before this program.
        world.start(7, 100.0, "");
        let mut stage = stage(folder.path());
        stage.app.update_multi_roblox();
        assert!(stage.wait(|app| app.pages.multi_roblox.waits_for == Some(Refusal::RobloxIsRunning)));
        assert_ne!(stage.dialog(), WindowKey::Main);
        assert!(stage.app.core.settings.flag(ENABLED, false));
        assert_eq!(stage.app.core.multi_roblox.running(), None);

        world.end(7);
        assert!(stage.wait(|app| app.core.multi_roblox.running() == Some(Method::Default)));
        assert!(stage.wait(|app| app.pages.multi_roblox.waits_for.is_none()));
        // The question is still open, but a new client is not closed by an old answer.
        world.start(8, 200.0, "");
        stage.app.close_roblox_for_multi_roblox();
        assert!(crate::platform::process::roblox_is_running());

        stage.app.set_multi_roblox(false);
        assert!(stage.wait(|app| app.core.multi_roblox.running().is_none()));
        // Without the setting it does not wait any more.
        stage.app.set_multi_roblox(true);
        assert!(stage.wait(|app| app.pages.multi_roblox.waits_for.is_some()));
        stage.app.set_multi_roblox(false);
        assert!(stage.wait(|app| app.pages.multi_roblox.attempt.is_none()));
        world.end(8);
        assert_eq!(stage.app.core.multi_roblox.running(), None);
        assert!(!stage.app.core.settings.flag(ENABLED, true));
    }
}
