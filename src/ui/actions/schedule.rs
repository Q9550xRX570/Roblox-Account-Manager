//! Starts and ends presets at their time.

use std::time::Duration;

use chrono::{Local, NaiveDateTime};

use crate::features::auto_rejoin::State;
use crate::features::client_list;
use crate::features::schedule::Event;
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::ScheduleWindow;

const PAUSE: Duration = Duration::from_secs(20);
impl App {
    pub fn open_schedule(&mut self) {
        let window = ScheduleWindow::new(&self.core);
        self.core.dialogs.close::<ScheduleWindow>();
        self.core.open(window);
    }

    /// Begins to look at the clock when something is planned.
    pub fn update_schedule(&mut self) {
        if self.core.schedule.is_on() {
            let now = Local::now().naive_local();
            self.core.restart_timer("schedule", PAUSE, move |app| app.check_schedule(now));
        } else {
            self.core.stop_timer("schedule");
        }
    }

    fn check_schedule(&mut self, last: NaiveDateTime) {
        let now = Local::now().naive_local();
        for (preset, event) in self.core.schedule.due(last, now) {
            match event {
                Event::Start => self.start_scheduled(&preset),
                Event::Stop => self.end_scheduled(&preset),
            }
        }
        self.core.restart_timer("schedule", PAUSE, move |app| app.check_schedule(now));
    }

    /// Nobody may be there to answer a question, so it starts without one.
    fn start_scheduled(&mut self, name: &str) {
        let Some(preset) = self.core.presets.find(name) else {
            return say!("[WARNING] Schedule: there is no preset {name} any more.");
        };
        let mut accounts = preset.accounts;
        accounts.retain(|account| self.core.store.get(account).is_some());
        if accounts.is_empty() {
            return say!("[WARNING] Schedule: no account of the preset {name} is saved any more.");
        }
        say!("[INFO] Schedule: starting the preset {name}");
        self.core.scheduled.insert(name.to_owned(), accounts.clone());
        let by = Some(name.to_owned());
        if preset.place_id.is_empty() && preset.private_server.is_empty() {
            self.start_home_for(by, accounts);
        } else {
            self.join_for(by, accounts, preset.place_id, preset.private_server);
        }
    }

    /// Closes the clients the schedule has started. Others of the same accounts stay.
    fn end_scheduled(&mut self, name: &str) {
        let Some(mut accounts) = self.core.scheduled.remove(name) else {
            return say!("[INFO] Schedule: the preset {name} was not started by the schedule, nothing is closed.");
        };
        let launched = self.core.launcher.end_scheduled(name);
        // Who was started by hand meanwhile goes on, and is still watched.
        accounts.retain(|account| launched.iter().all(|(name, _, is_last)| name != account || *is_last));
        for account in accounts {
            // Auto-Rejoin would start it again.
            if self.core.auto_rejoin.status(&account).state != State::Inactive {
                self.core.auto_rejoin.stop(&account);
            }
        }
        say!("[INFO] Schedule: closing the preset {name}");
        let owners = self.core.owners.clone();
        let work = move || {
            let clients = launched.iter().flat_map(|(_, launch, _)| client_list::started_by(&owners, launch));
            client_list::close(&clients.collect::<Vec<_>>())
        };
        self.core.tasks.run("schedule", work, |app, failed| {
            app.pages.clients.look_again();
            if failed > 0 {
                say!("[WARNING] Schedule: {failed} client(s) could not be closed.");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::features::presets::Preset;
    use crate::ui::headless::testing;

    #[test]
    fn a_planned_preset_starts_without_a_question() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.app.core.save_setting("confirm_before_launch", true);
        let accounts = vec!["A".into(), "gone".into()];
        let preset = Preset { name: "Night".into(), accounts, place_id: "1".into(), ..Preset::default() };
        stage.app.core.presets.save(preset).unwrap();
        stage.app.start_scheduled("Night");
        assert!(stage.titles().is_empty());
        assert_eq!(stage.app.core.scheduled["Night"], ["A"]);
        stage.app.end_scheduled("Night");
        assert!(stage.app.core.scheduled.is_empty());
        stage.app.start_scheduled("Unknown");
        assert!(stage.app.core.scheduled.is_empty());
    }
}
