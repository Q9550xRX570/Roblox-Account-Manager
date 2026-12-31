//! Closing open clients and joining their game again.

use crate::features::auto_rejoin::State;
use crate::features::client_list::{self, Client};
use crate::platform::process::Identity;
use crate::roblox::launch::Destination;
use crate::say;
use crate::ui::app::{App, Core};

/// A client writes its start a moment after it was launched.
const START: f64 = 120.0;

impl Core {
    /// The game this program has started in a client, by name when it was joined before.
    pub fn game_of(&self, username: &str, client: Identity) -> Option<String> {
        let (time, target) = self.launcher.last_target(username)?;
        if (client.started() - time).abs() > START || target.place_id.is_empty() {
            return None;
        }
        let known =
            self.recent.list(50).into_iter().find(|game| game.place_id == target.place_id && !game.name.is_empty());
        Some(known.map_or_else(|| format!("Place {}", target.place_id), |game| game.name))
    }

    /// Where an account goes when it joins again.
    fn target_of(&self, username: &str) -> Option<Destination> {
        let target = self.launcher.last_target(username).map(|(_, target)| target);
        target.or_else(|| {
            let config = self.auto_rejoin.config(username).filter(|config| !config.join_user)?;
            Some(Destination {
                place_id: config.place_id,
                private_server: config.private_server,
                job_id: String::new(),
            })
        })
    }
}

impl App {
    fn close_clients(&mut self, clients: Vec<Identity>, then: impl FnOnce(&mut App) + Send + 'static) {
        self.core.tasks.run(
            "close clients",
            move || client_list::close(&clients),
            |app, failed| {
                app.pages.clients.look_again();
                if failed > 0 {
                    let text = format!("{failed} client(s) could not be closed. They may run as administrator.");
                    return app.core.show_error("Close Clients", text);
                }
                then(app);
            },
        );
    }

    pub fn ask_to_close_clients(&mut self, clients: Vec<Client>) {
        let is_watched = |name: &str| self.core.auto_rejoin.status(name).state != State::Inactive;
        let mut watched: Vec<String> = clients.iter().map(|client| client.username.clone()).collect();
        watched.retain(|name| is_watched(name));
        let mut text = match clients.as_slice() {
            [] => return,
            [client] => format!("Close the client of {}?", client.name()),
            _ => format!("Close {} clients?", clients.len()),
        };
        if !watched.is_empty() {
            text += &format!("\n\nAuto-Rejoin stops for {}, otherwise it would join again.", watched.join(", "));
        }
        self.core.ask("Close Clients", text, true, move |app| {
            for name in &watched {
                app.core.auto_rejoin.stop(name);
            }
            say!("[INFO] Closing {} client(s)", clients.len());
            app.close_clients(clients.iter().map(|client| client.identity).collect(), |_| {});
        });
    }

    /// Closes a client and joins the last game of its account again.
    pub fn ask_to_rejoin(&mut self, client: Client) {
        let name = client.username.clone();
        if self.core.auto_rejoin.status(&name).state != State::Inactive {
            let text = format!("Close the client of {name}? Auto-Rejoin joins again in a moment.");
            return self.core.ask("Rejoin", text, true, move |app| app.close_clients(vec![client.identity], |_| {}));
        }
        let Some(target) = self.core.target_of(&name) else {
            let text = "The program does not know which game this is, because it was started somewhere else. Join it \
                        from the Accounts page.";
            return self.core.show_error("Unknown Game", text);
        };
        let text = format!("Close the client of {name} and join the same game again?");
        self.core.ask("Rejoin", text, true, move |app| {
            app.close_clients(vec![client.identity], move |app| app.launch_again(name, target));
        });
    }
}
