//! The work that goes on in the background: what runs from the start and how it ends.

use super::data::{BACKUP, BACKUP_START};
use crate::features::headless;
use crate::roblox::launch;
use crate::say;
use crate::ui::actions::tray;
use crate::ui::app::App;
use crate::ui::dialogs::{AntiAfkAccounts, AutoHide};

const INSTALLER_FIX: &str = "roblox_installer_fix";

impl App {
    /// Starts everything the settings ask for. Once, when the accounts are open.
    pub fn start_services(&mut self) {
        let settings = &self.core.settings;
        let (activity, headless) =
            (settings.flag("presence_indicator", false), settings.flag("headless_manager_enabled", false));
        if activity {
            self.set_activity_monitor(true);
        }
        if headless {
            self.core.headless.start();
        }
        let anti_afk = &self.pages.anti_afk.config;
        if anti_afk.enabled {
            self.core.anti_afk.start(anti_afk.clone());
        }
        self.update_multi_roblox();
        self.update_ram_boost();
        self.update_renamer();
        self.update_grid_keys(tray::START_TRIES);
        // Puts installers back that were moved before a crash when the setting is off.
        self.set_installer_fix(self.core.settings.flag(INSTALLER_FIX, false));
        self.apply_saved_roblox_settings();
        self.check_chromium();
        self.update_schedule();
        self.core.restart_timer(BACKUP, BACKUP_START, Self::back_up);
        if self.core.settings.flag(tray::SETTING, false) {
            self.start_tray(tray::START_TRIES);
        }
    }

    /// Stops everything and undoes changes that belong to the running program.
    pub fn stop_services(&mut self) {
        self.tray = None;
        self.notice_icon = None;
        self.core.stop_timer(BACKUP);
        self.core.stop_timer("schedule");
        self.release_grid_keys();
        self.core.cookies.stop();
        self.core.browsers.stop();
        self.core.launcher.stop_batches();
        self.core.same_server.stop();
        self.core.auto_rejoin.stop_all();
        // Both put windows back, Anti-AFK needs the Headless Manager for it.
        self.core.anti_afk.finish();
        self.core.headless.stop();
        self.set_activity_monitor(false);
        self.leave_multi_roblox();
        self.core.renamer.stop();
        self.core.ram_boost.stop();
        // Starting the client directly moves them as well, whatever the setting says.
        launch::restore_installers();
        if let Err(failure) = self.core.roblox_settings.release() {
            say!("[ERROR] {}: {}", failure.title, failure.detail);
        }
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

    /// Saves the settings of the Anti-AFK page and uses them.
    pub fn change_anti_afk(&mut self) {
        let config = self.pages.anti_afk.config.clone();
        config.save(&self.core.settings);
        if config.enabled { self.core.anti_afk.start(config) } else { self.core.anti_afk.stop() }
    }

    pub fn ask_for_anti_afk_accounts(&mut self) {
        let dialog = AntiAfkAccounts::new(&self.core, &self.pages.anti_afk.config.accounts);
        self.core.open(dialog);
    }

    pub fn set_headless_manager(&mut self, on: bool) {
        self.core.save_setting("headless_manager_enabled", on);
        if on { self.core.headless.start() } else { self.core.headless.stop() }
    }

    pub fn ask_for_auto_hide(&mut self) {
        let dialog = AutoHide::new(&self.core);
        self.core.open(dialog);
    }

    /// Chooses whether the windows of accounts are hidden as soon as they open.
    pub fn set_auto_hide(&mut self, names: &[String], hide: bool) {
        let (key, value) = headless::change_auto_hide(&self.core.settings, names, hide);
        self.core.save_setting(key, value);
        say!("[INFO] Auto Hide {} for {}.", if hide { "on" } else { "off" }, names.join(", "));
        if self.core.headless.is_on() {
            let hidden = self.core.headless.set_auto_hide(if hide { names } else { &[] });
            if hidden > 0 {
                say!("[INFO] Hid {hidden} running Roblox window(s) now.");
            }
        } else if hide {
            let text = "Auto Hide is saved, but windows are only hidden while the Headless Manager is on.\n\n\
                Turn on the Headless Manager now?";
            self.core.ask("Headless Manager Is Off", text, true, |app| app.set_headless_manager(true));
        }
    }
}
