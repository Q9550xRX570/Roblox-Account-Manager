//! What the Multi Roblox page does.

use std::ffi::OsString;
use std::thread;
use std::time::{Duration, Instant};

use crate::core::paths;
use crate::features::multi_roblox::{Method, Refusal};
use crate::platform::process::{close_roblox, roblox_is_running};
use crate::platform::{active_window, security};
use crate::ui::app::App;
use crate::ui::dialogs::Message;

const TITLE: &str = "Multi Roblox";
const ENABLED: &str = "multi_roblox_enabled";

impl App {
    pub fn set_multi_roblox(&mut self, on: bool) {
        self.core.save_setting(ENABLED, on);
        self.update_multi_roblox();
    }

    pub fn set_multi_roblox_method(&mut self, method: Method) {
        let (key, value) = method.setting();
        self.core.save_setting(key, value);
        if method == Method::Handle64 && !security::is_admin() {
            return self
                .ask_to_restart_as_admin(|app| app.set_multi_roblox_method(Method::Default));
        }
        self.update_multi_roblox();
    }

    /// Starts or stops Multi Roblox until it is as the settings say, one step after the other.
    pub fn update_multi_roblox(&mut self) {
        let method = Method::load(&self.core.settings);
        let wanted = self.core.settings.flag(ENABLED, false).then_some(method);
        if self.pages.multi_roblox.busy || self.core.multi_roblox.running() == wanted {
            return;
        }
        self.pages.multi_roblox.busy = true;
        let multi_roblox = self.core.multi_roblox.clone();
        let Some(method) = wanted else {
            self.core.tasks.run(
                "stop multi roblox",
                move || multi_roblox.stop(),
                |app, ()| {
                    app.pages.multi_roblox.busy = false;
                    app.update_multi_roblox();
                },
            );
            return;
        };
        self.start_multi_roblox(method, true);
    }

    fn start_multi_roblox(&mut self, method: Method, first: bool) {
        let (multi_roblox, launcher) = (self.core.multi_roblox.clone(), self.core.launcher.clone());
        let start = move || {
            if !first {
                // The user agreed to close the clients.
                let _ = close_roblox();
                let start = Instant::now();
                while roblox_is_running() && start.elapsed() < Duration::from_secs(3) {
                    thread::sleep(Duration::from_millis(200));
                }
            }
            multi_roblox.start(method, &launcher)
        };
        self.core.tasks.run(
            "start multi roblox",
            start,
            move |app, result| match result {
                Ok(()) => {
                    app.pages.multi_roblox.busy = false;
                    app.update_multi_roblox();
                }
                Err(Refusal::RobloxIsRunning) if first => {
                    let text = "Roblox is currently running.\n\
                    Multi Roblox (default) must be enabled before Roblox starts.\n\
                    Do you want to close all Roblox processes now?";
                    let question = Message::question(TITLE, text, true, move |app| {
                        app.start_multi_roblox(method, false)
                    });
                    app.core.open(question.otherwise(App::give_up_multi_roblox));
                }
                Err(Refusal::NeedsAdmin) => app.ask_to_restart_as_admin(App::give_up_multi_roblox),
                Err(refusal) => {
                    app.core.show_error(TITLE, refusal.message());
                    app.give_up_multi_roblox();
                }
            },
        );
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
            let (arguments, _) = paths::take_data_dir_argument(std::env::args_os().skip(1));
            let folder = app.core.data_dir.clone().into_os_string();
            let arguments: Vec<String> = arguments
                .into_iter()
                .chain([OsString::from("--data-dir"), folder])
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect();
            let owner = active_window();
            let restart = move || security::restart_as_admin(owner, &arguments);
            app.core
                .tasks
                .run("restart", restart, move |app, result| match result {
                    Ok(()) => app.quit(),
                    Err(error) => {
                        app.core.show_error(
                            "Error",
                            format!("Failed to restart as administrator:\n{error}"),
                        );
                        otherwise(app);
                    }
                });
        });
        self.core.open(question.otherwise(otherwise));
    }

    pub fn download_handle64(&mut self) {
        self.pages.multi_roblox.downloading = true;
        let multi_roblox = self.core.multi_roblox.clone();
        self.core.tasks.run(
            "download handle64",
            move || multi_roblox.download_tool(),
            |app, _| {
                app.pages.multi_roblox.downloading = false;
                app.pages.multi_roblox.has_tool = app.core.multi_roblox.tool().is_some();
            },
        );
    }
}
