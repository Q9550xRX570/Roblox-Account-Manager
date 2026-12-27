//! Accounts that join again on their own.

use crate::features::auto_rejoin::Config;
use crate::ui::actions::save_failed;
use crate::ui::app::App;
use crate::ui::dialogs::RejoinSetup;

impl App {
    pub fn ask_for_rejoin_accounts(&mut self) {
        let dialog = RejoinSetup::add(&self.core);
        self.core.open(dialog);
    }

    pub fn ask_to_change_rejoin(&mut self, account: &str) {
        if let Some(config) = self.core.auto_rejoin.config(account) {
            self.core.open(RejoinSetup::edit(account, &config));
        }
    }

    pub fn save_rejoin(&mut self, accounts: &[String], config: &Config) {
        if let Err(error) = self.core.auto_rejoin.save(accounts, config) {
            let failure = save_failed(
                "AUTO_REJOIN_SAVE_FAILED",
                "Auto-Rejoin Could Not Be Saved",
                error,
            );
            self.core.show_failure(&failure);
        }
    }

    pub fn ask_to_remove_rejoin(&mut self, account: String) {
        let text = format!("Remove auto-rejoin for '{account}'?");
        self.core.ask("Remove Auto-Rejoin", text, true, move |app| {
            if let Err(error) = app.core.auto_rejoin.remove(&account) {
                let failure = save_failed(
                    "AUTO_REJOIN_SAVE_FAILED",
                    "Auto-Rejoin Could Not Be Saved",
                    error,
                );
                app.core.show_failure(&failure);
            }
        });
    }
}
