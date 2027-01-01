//! Joining games.

use std::sync::Arc;

use crate::core::Outcome;
use crate::features::connect;
use crate::features::games::Game;
use crate::features::launching::LaunchService;
use crate::features::multi_roblox;
use crate::features::same_server::{Choose, Doing, NOT_TOGETHER, Progress, Stage};
use crate::platform::process;
use crate::roblox::launch::Destination;
use crate::roblox::{api, is_place_id, share_link};
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::{Choice, Friends, GamesSelector, Input, Message, PrivateServers, SameServerProgress};
use crate::ui::pages::Page;
use crate::ui::pages::accounts::{JoinMode, Together};

type Work = Box<dyn FnOnce(&LaunchService, &[String]) -> Outcome + Send>;

impl App {
    /// The selected accounts. Explains what is missing without a selection.
    pub(super) fn selected_accounts(&mut self, hint: &str) -> Option<Vec<String>> {
        let names = self.pages.accounts.selection(&self.core);
        if names.is_empty() {
            self.core.show_error("No selection", hint);
            return None;
        }
        Some(names)
    }

    /// Asks before accounts with a bad cookie are used.
    pub(super) fn accept_invalid(&mut self, names: Vec<String>, then: impl FnOnce(&mut App, Vec<String>) + 'static) {
        let flagged: Vec<&str> = names
            .iter()
            .filter(|name| self.core.store.get(name).is_some_and(|account| account.cookie_valid == Some(false)))
            .map(String::as_str)
            .collect();
        if flagged.is_empty() {
            return then(self, names);
        }
        let text = format!(
            "The following account(s) received repeated unauthorized responses during cookie validation:\n\n  \
             {}\n\nWould you like to try launching anyway?",
            flagged.join(", ")
        );
        self.core.ask("Cookie May Be Invalid", text, true, move |app| then(app, names));
    }

    /// Asks before a launch when the user wants that.
    pub(super) fn confirm_launch(
        &mut self,
        action: &str,
        names: Vec<String>,
        then: impl FnOnce(&mut App, Vec<String>) + 'static,
    ) {
        if !self.core.settings.flag("confirm_before_launch", false) {
            return then(self, names);
        }
        let text = match names.as_slice() {
            [name] => format!("Launch {action} for {name}?"),
            _ => {
                let mut list = names.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
                if names.len() > 5 {
                    list += &format!(" (+{} more)", names.len() - 5);
                }
                format!("Launch {action} for {} accounts:\n{list}", names.len())
            }
        };
        self.core.ask("Confirm Launch", text, true, move |app| then(app, names));
    }

    fn check_and_confirm(
        &mut self,
        action: &'static str,
        names: Vec<String>,
        then: impl FnOnce(&mut App, Vec<String>) + 'static,
    ) {
        self.accept_invalid(names, move |app, names| app.confirm_launch(action, names, then));
    }

    fn start_launch(&mut self, names: Vec<String>, work: Work) {
        let service: Arc<LaunchService> = self.core.launcher.clone();
        self.core.tasks.run("launch", move || work(&service, &names), |app, result| {
            if let Err(failure) = result {
                app.core.show_failure(&failure);
            }
        });
    }

    /// Leaves out the accounts that were not started yet.
    pub fn stop_launching(&mut self) {
        let text = if self.core.launcher.stop_batches() {
            "The accounts that were still waiting are not launched. Clients that are already open stay open."
        } else {
            "All accounts were launched already."
        };
        self.core.show_info("Stop Launching", text);
    }

    /// The button that joins, as the user has set it.
    pub fn join_with(&mut self, mode: JoinMode) {
        match mode {
            JoinMode::Place => self.join_place(),
            JoinMode::User => self.join_user(),
            JoinMode::JobId => self.ask_for_job_id(),
            JoinMode::SmallServer => self.join_small_server(),
            JoinMode::NearestServer => self.join_nearest_server(),
        }
    }

    pub fn join_place(&mut self) {
        let Some(names) = self.selected_accounts("Please select at least one account first.") else { return };
        let place_id = self.pages.accounts.place_id.trim().to_owned();
        let private_server = self.pages.accounts.private_server.trim().to_owned();
        self.accept_invalid(names, move |app, names| {
            if place_id.is_empty() && private_server.is_empty() {
                let text = "Enter a Place ID or a Private Server Link.";
                return app.core.show_error("Missing Place ID", text);
            }
            app.confirm_launch("Join Place ID", names, move |app, names| {
                app.join(names, place_id, private_server);
            });
        });
    }

    /// Starts a game. Without a place the private server link has to name it.
    pub(super) fn join(&mut self, names: Vec<String>, place_id: String, private_server: String) {
        self.join_for(None, names, place_id, private_server);
    }

    /// Like [`Self::join`], for a preset of the schedule when it has a name.
    pub(super) fn join_for(
        &mut self,
        preset: Option<String>,
        names: Vec<String>,
        place_id: String,
        private_server: String,
    ) {
        if !place_id.is_empty() {
            return self.join_known(preset, names, place_id.clone(), private_server, place_id);
        }
        let cookie = names.first().and_then(|name| self.core.store.get(name)).map(|account| account.cookie);
        let link = private_server.clone();
        self.core.tasks.run(
            "resolve server",
            move || share_link::resolve(&link, cookie.as_deref()),
            move |app, target| match target {
                Some(target) => app.join_known(preset, names, String::new(), private_server, target.place_id),
                None => app.core.show_error(
                    "Invalid Private Server",
                    "Could not resolve a Place ID from the Private Server Link.",
                ),
            },
        );
    }

    fn join_known(
        &mut self,
        preset: Option<String>,
        names: Vec<String>,
        place_id: String,
        private_server: String,
        shown: String,
    ) {
        match names.as_slice() {
            [name] => say!("[INFO] Joining place {shown} for {name}"),
            _ => say!("[INFO] Joining place {shown} for {} accounts", names.len()),
        }
        let server = private_server.clone();
        let target = Destination { place_id, private_server, job_id: String::new() };
        self.start_launch(
            names,
            Box::new(move |service, names| {
                service.launch_for(preset.as_deref(), "join_place", "Joined", names, &target)
            }),
        );
        let recent = self.core.recent.clone();
        let limit = self.core.settings.integer("max_recent_games", 10, 5..=50) as usize;
        self.core.tasks.run(
            "recent game",
            move || {
                let name = api::game_name(&shown).unwrap_or_default();
                recent.add(&shown, &name, &server, limit)
            },
            |_, saved| {
                if let Err(error) = saved {
                    say!("[WARNING] The recent game could not be saved: {error}");
                }
            },
        );
    }

    /// Joins the game of the user in the box.
    pub fn join_user(&mut self) {
        let Some(names) = self.selected_accounts("Please select at least one account.") else { return };
        let target = self.pages.accounts.user.trim().to_owned();
        if target.is_empty() {
            return self.core.show_error("Missing Username", "Enter the name of the user you want to join.");
        }
        self.check_and_confirm("Join User", names, move |app, names| app.send_to_user(names, target));
    }

    fn send_to_user(&mut self, names: Vec<String>, target: String) {
        let recent = self.core.recent_users.clone();
        let work = move |service: &LaunchService, names: &[String]| {
            service.join_user(names, &target, || {
                if let Err(error) = recent.add(&target) {
                    say!("[WARNING] The recent user could not be saved: {error}");
                }
            })
        };
        self.start_launch(names, Box::new(work));
    }

    pub fn delete_recent_user(&mut self, name: &str) {
        if let Err(error) = self.core.recent_users.remove(name) {
            self.core.show_error("Remove User", format!("The user could not be removed:\n{error}"));
        }
    }

    /// Starts one account where it was before.
    pub(super) fn launch_again(&mut self, name: String, target: Destination) {
        self.start_launch(
            vec![name],
            Box::new(move |service, names| service.launch_all("rejoin", "Joined", names, &target)),
        );
    }

    /// Asks for the place, the user or the server all selected accounts join.
    pub fn ask_where_to_send(&mut self, target: Together) {
        let Some(names) = self.selected_accounts("Please select at least one account.") else { return };
        if names.len() > 1 && !self.core.settings.flag(multi_roblox::ENABLED, false) {
            let text = "Multi Roblox is turned off, so every new client closes the one before.\n\n\
                        Open the Multi Roblox page to turn it on? Choose No to go on without it.";
            let answer = move |app: &mut App, opens| {
                if opens { app.open_page(Page::MultiRoblox) } else { app.ask_for_target(target, names) }
            };
            return self.core.open(Message::yes_no_cancel("Multi Roblox Is Off", text, answer));
        }
        self.ask_for_target(target, names);
    }

    /// Asks which of the selected accounts the others connect with.
    pub fn ask_to_connect(&mut self) {
        let Some(names) = self.selected_accounts("Please select at least two accounts.") else { return };
        if names.len() < 2 || names.len() > connect::MOST + 1 {
            let text = format!("Select 2 to {} accounts, one of them gets the requests.", connect::MOST + 1);
            return self.core.show_error("Connect Accounts", text);
        }
        let text = "The others send a connection request to this account, and it accepts them:";
        self.core.open(Choice::new("Connect Accounts", text, names.clone(), 0, move |app, index| {
            let (store, target) = (app.core.store.clone(), names[index].clone());
            let work = move || connect::connect(&store, &target, &names);
            app.core.tasks.run("connect accounts", work, |app, result| match result {
                Ok(text) => app.core.show_info("Connect Accounts", text),
                Err(failure) => app.core.show_failure(&failure),
            });
        }));
    }

    fn ask_for_target(&mut self, target: Together, names: Vec<String>) {
        let page = &self.pages.accounts;
        let (label, known) = match target {
            Together::Server | Together::Game => ("Place ID of the game:", &page.place_id),
            Together::User => ("Username:", &page.user),
            Together::PrivateServer => ("VIP link or share link:", &page.private_server),
        };
        let place = page.place_id.trim().to_owned();
        let input = Input::new(target.name(), label, known.trim(), move |app, answer| {
            let answer = answer.trim().to_owned();
            if answer.is_empty() {
                return;
            }
            if matches!(target, Together::Server | Together::Game) && !is_place_id(&answer) {
                return app.core.show_error("Invalid Place ID", "The Place ID can only contain digits.");
            }
            app.accept_invalid(names, move |app, names| match target {
                Together::Server if app.can_bring_together(&names) => {
                    app.bring_together(names, answer, Choose::Emptiest);
                }
                Together::Server => {
                    app.start_launch(names, Box::new(move |service, names| service.join_same_server(names, &answer)));
                }
                Together::Game => app.join(names, answer, String::new()),
                Together::User => app.send_to_user(names, answer),
                // A link names its game, only a code needs the one in the box.
                Together::PrivateServer if answer.contains("://") => app.join(names, String::new(), answer),
                Together::PrivateServer => app.join(names, place, answer),
            });
        });
        self.core.open(input);
    }

    fn place_for_server(&mut self) -> Option<String> {
        let place_id = self.pages.accounts.place_id.trim().to_owned();
        if place_id.is_empty() {
            self.core.show_error("Missing Info", "Please enter a Place ID first.");
            return None;
        }
        Some(place_id)
    }

    pub fn ask_for_job_id(&mut self) {
        let Some(names) = self.selected_accounts("Please select at least one account.") else { return };
        let Some(place_id) = self.place_for_server() else { return };
        let input = Input::new("Join by Job ID", "Enter the Job ID (Game ID):", "", move |app, job_id| {
            let job_id = job_id.trim().to_owned();
            if job_id.is_empty() {
                return;
            }
            app.check_and_confirm("Join by Job ID", names, move |app, names| {
                say!("[INFO] join_job_id: {} accounts -> place {place_id} job {job_id}", names.len());
                let target = Destination { place_id, private_server: String::new(), job_id };
                app.start_launch(
                    names,
                    Box::new(move |service, names| {
                        service.launch_all("join_job_id", "Joined", names, &target)
                    }),
                );
            });
        });
        self.core.open(input);
    }

    pub fn join_small_server(&mut self) {
        let Some(names) = self.selected_accounts("Please select at least one account.") else { return };
        let Some(place_id) = self.place_for_server() else { return };
        self.check_and_confirm("Join Small Server", names, move |app, names| {
            app.start_launch(
                names,
                Box::new(move |service, names| service.join_small_server(names, &place_id)),
            );
        });
    }

    pub fn join_nearest_server(&mut self) {
        let Some(names) = self.selected_accounts("Please select at least one account.") else { return };
        let Some(place_id) = self.place_for_server() else { return };
        self.check_and_confirm("Join Lowest Ping", names, move |app, names| {
            if app.can_bring_together(&names) {
                return app.bring_together(names, place_id, Choose::Nearest);
            }
            let Some(search) = app.core.launcher.search() else { return };
            let accounts = names.clone();
            let work = move || search.run(&accounts, &place_id);
            app.core.tasks.run("lowest ping", work, |app, found| match found {
                Ok(Some(target)) => {
                    let launch = move |service: &LaunchService, names: &[String]| {
                        service.launch_all("join_nearest_server", "Joined", names, &target)
                    };
                    app.start_launch(names, Box::new(launch));
                }
                Ok(None) => {}
                Err(failure) => app.core.show_failure(&failure),
            });
        });
    }

    /// Without Multi Roblox every client closes the one before, so nobody can wait for the others.
    fn can_bring_together(&self, names: &[String]) -> bool {
        names.len() > 1 && self.core.settings.flag(multi_roblox::ENABLED, false)
    }

    /// Sends several accounts into one server and looks whether they arrive. A window shows how far it is.
    fn bring_together(&mut self, names: Vec<String>, place_id: String, choose: Choose) {
        let service = self.core.same_server.clone();
        if service.is_running() {
            let text = "Other accounts are brought together right now. Wait until they are, or stop it first.";
            self.core.show_error("Same Server", text);
            return self.show_same_server();
        }
        let accounts = names.iter().map(|name| (name.clone(), Stage::Waiting)).collect();
        // The window does not show the last run until the new one has begun.
        service.show(Progress { accounts, attempt: 1, tries: 1, doing: Doing::Searching });
        self.show_same_server();
        self.core.tasks.run("same server", move || service.run(&names, &place_id, choose), |app, result| {
            let Err(failure) = result else { return };
            // The window says who is missing, but not why an account could not be started.
            let progress = app.core.same_server.progress();
            let has_reason = progress.is_none_or(|progress| {
                progress.accounts.iter().any(|(_, stage)| matches!(stage, Stage::Failed | Stage::Closed))
            });
            let is_shown = app.core.dialogs.find::<SameServerProgress>().is_some();
            if !is_shown || has_reason || failure.code != NOT_TOGETHER {
                app.core.show_failure(&failure);
            }
        });
    }

    pub fn show_same_server(&mut self) {
        let Some(progress) = self.core.same_server.progress() else { return };
        self.core.dialogs.close::<SameServerProgress>();
        self.core.open(SameServerProgress::new(progress.accounts.len()));
    }

    pub fn launch_home(&mut self) {
        let Some(names) = self.selected_accounts("Please select an account first.") else { return };
        self.check_and_confirm("Launch Roblox Home", names, Self::start_home);
    }

    pub(super) fn start_home(&mut self, names: Vec<String>) {
        self.start_home_for(None, names);
    }

    pub(super) fn start_home_for(&mut self, preset: Option<String>, names: Vec<String>) {
        match names.as_slice() {
            [name] => say!("[INFO] Launching Roblox Home for {name}"),
            _ => say!("[INFO] Launching Roblox Home for {} accounts", names.len()),
        }
        self.start_launch(
            names,
            Box::new(move |service, names| {
                let home = Destination::default();
                service.launch_for(preset.as_deref(), "launch_home", "Launched Roblox Home for", names, &home)
            }),
        );
    }

    pub fn launch_browser_home(&mut self) {
        let names = self.pages.accounts.selection(&self.core);
        if names.len() != 1 {
            let text = "Select one account to launch Roblox Home in a browser.";
            return self.core.show_error("Select One Account", text);
        }
        self.check_and_confirm("Browser Home", names, |app, names| {
            let browsers = app.core.browsers.clone();
            app.core.tasks.run(
                "browser home",
                move || browsers.open_home(&names[0]),
                |app, result| {
                    if let Err(failure) = result {
                        app.core.show_failure(&failure);
                    }
                },
            );
        });
    }

    pub fn ask_to_close_roblox(&mut self) {
        self.core.tasks.run("find roblox", process::roblox_is_running, |app, running| {
            if !running {
                return app.core.show_info("Roblox Processes", "No Roblox processes were found.");
            }
            let text = "Close every running Roblox process?";
            app.core.ask("Kill Roblox Processes", text, false, |app| {
                app.core.tasks.run("close roblox", process::close_roblox, |app, result| match result {
                    Ok(message) => app.core.show_info("Roblox Processes Closed", message),
                    Err(failure) => app.core.show_failure(&failure),
                });
            });
        });
    }

    /// Remembers the inputs and shows the name of their game.
    pub(crate) fn look_up_game(&mut self) {
        let page = &self.pages.accounts;
        let inputs = (page.place_id.clone(), page.private_server.clone());
        let place_id = inputs.0.trim().to_owned();
        let private_server = inputs.1.trim().to_owned();
        self.core.save_setting("last_place_id", place_id.as_str());
        self.core.save_setting("last_private_server", private_server.as_str());
        if place_id.is_empty() && private_server.is_empty() || !place_id.is_empty() && !is_place_id(&place_id) {
            return;
        }
        let first = self.pages.accounts.selection(&self.core).into_iter().next();
        let cookie = first.and_then(|name| self.core.store.get(&name)).map(|account| account.cookie);
        let find = move || {
            let place_id = if place_id.is_empty() {
                share_link::resolve(&private_server, cookie.as_deref())?.place_id
            } else {
                place_id
            };
            api::game_name(&place_id)
        };
        self.core.tasks.run("game name", find, move |app, name| {
            app.pages.accounts.set_game_name(&inputs, name.as_deref());
        });
    }

    pub fn delete_recent_game(&mut self, game: &Game) {
        if let Err(error) = self.core.recent.remove(&game.place_id, &game.private_server) {
            let text = format!("The recent game could not be deleted:\n{error}");
            self.core.show_error("Delete Recent Game", text);
        }
    }

    pub fn open_games_selector(&mut self) {
        let selector = GamesSelector::new(&mut self.core);
        self.core.open(selector);
    }

    /// The friends of the first selected account.
    pub fn open_friends(&mut self) {
        let Some(names) = self.selected_accounts("Select the account whose friends you want to see.") else { return };
        let window = Friends::new(&self.core, &names[0]);
        self.core.dialogs.close::<Friends>();
        self.core.open(window);
    }

    pub fn open_private_servers(&mut self) {
        let selected = self.pages.accounts.selection(&self.core);
        let window = PrivateServers::new(&self.core, selected.first().map(String::as_str));
        self.core.dialogs.close::<PrivateServers>();
        self.core.open(window);
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::headless::testing;

    #[test]
    fn accounts_that_wait_can_be_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.app.core.settings.save("launch_delay_seconds", 60).unwrap();
        stage.app.start_home(vec!["A".into(), "B".into()]);
        assert!(stage.wait(|app| app.core.launcher.is_busy()));
        stage.app.stop_launching();
        assert_eq!(stage.titles(), ["Stop Launching"]);
        assert!(!stage.app.core.launcher.is_busy());
        // There is no internet in a test, so the first account tells what went wrong.
        for _ in 0..1000 {
            if stage.titles().len() == 2 {
                return;
            }
            stage.settle();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the launch did not end: {:?}", stage.titles());
    }
}
