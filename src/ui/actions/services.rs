//! The work that goes on in the background: what runs from the start and how it ends.

use crate::ui::app::App;

impl App {
    /// Starts everything the settings ask for. Once, when the accounts are open.
    pub fn start_services(&mut self) {
        if self.core.settings.flag("presence_indicator", false) {
            self.set_activity_monitor(true);
        }
    }

    /// Stops everything and undoes changes that belong to the running program.
    pub fn stop_services(&mut self) {
        self.core.auto_rejoin.stop_all();
        self.set_activity_monitor(false);
    }

    pub fn set_activity_monitor(&mut self, on: bool) {
        if on {
            let tasks = self.core.tasks.clone();
            self.core.activity.start(move |usage| tasks.post(move |app| app.pages.accounts.activity = usage));
        } else {
            self.core.activity.stop();
            self.pages.accounts.activity.clear();
        }
    }
}
