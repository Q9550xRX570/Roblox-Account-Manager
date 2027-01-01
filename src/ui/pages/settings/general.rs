//! How the program itself behaves.

use crate::core::language::{self, Language};
use crate::features::notices;
use crate::features::roblox_plus::{SHOWS_PLUS, SHOWS_PREMIUM};
use crate::features::shortcuts::Place;
use crate::say;
use crate::ui::actions::tray;
use crate::ui::app::{App, Core};
use crate::ui::pages::form::{Form, Number};
use crate::ui::style::Interface;

/// A shortcut that is on or off.
#[derive(Clone, Copy, Default)]
pub struct Shortcut {
    pub on: bool,
    /// Windows is working on it.
    pub busy: bool,
}

pub struct General {
    pub start_menu: Shortcut,
    pub startup: Shortcut,
    /// Looking for a newer version because the user asked for it.
    pub checking: bool,
}

impl General {
    pub fn new(core: &Core) -> Self {
        let shortcut = |place| Shortcut { on: core.shortcuts.exists(place), busy: false };
        Self { start_menu: shortcut(Place::StartMenu), startup: shortcut(Place::Startup), checking: false }
    }

    pub fn shortcut(&mut self, place: Place) -> &mut Shortcut {
        match place {
            Place::StartMenu => &mut self.start_menu,
            Place::Startup => &mut self.startup,
        }
    }

    pub fn show(&mut self, form: &mut Form) {
        form.section("INTERFACE");
        let current = form.core.appearance.interface();
        for (interface, hint) in [
            (Interface::Classic, "The account list with its actions next to it."),
            (Interface::Modern, "Round panels, accounts as cards and a bar at the bottom that starts them."),
        ] {
            if form.option(interface.name(), interface == current, hint) {
                form.core.act(move |app| app.set_interface(interface));
            }
        }

        form.section("LANGUAGE");
        for language in Language::ALL {
            if form.option(language.name(), language == language::current(), "") {
                form.core.act(move |app| app.set_language(language));
            }
        }

        form.section("WINDOW");
        let hint = "Keep this window above all other windows.\nUseful when managing accounts alongside other apps.";
        if let Some(on) = form.setting("enable_topmost", false, "Always on Top", hint) {
            say!("[INFO] Always on Top {}", if on { "enabled" } else { "disabled" });
        }
        let hint = "Keep Roblox Account Manager running in the system tray when the main window is closed.\n\
            Use the tray icon to show the window again or exit the application.";
        let on = form.core.settings.flag(tray::SETTING, false);
        if let Some(on) = form.check_box("Hide to System Tray", on, true, hint) {
            form.core.act(move |app| app.set_tray(on));
        }
        let hint = "Tell you with a notification of Windows when an account has to sign in again\n\
            or when Auto-Rejoin has given up. Click it to open the program.";
        form.setting(notices::SETTING, false, "Windows Notifications", hint);
        let hint = "Fade between pages and highlight buttons when you point at or click them.\n\
            Turned off automatically when Windows animations are off. Takes effect on the next start.";
        form.setting("ui_animations", true, "Smooth Animations", hint);

        form.section("LAUNCH");
        let hint = "Show a confirmation prompt before any Roblox join/launch action.\nPrevents accidental launches.";
        form.setting("confirm_before_launch", false, "Confirm Before Launch", hint);
        form.number(Number {
            key: "launch_delay_seconds",
            caption: "Launch Delay",
            hint: "Wait this long between accounts during bulk launches.\nSet to 0 to disable the additional delay.",
            default: 0.5,
            range: 0.0..=300.0,
            step: 0.5,
            decimals: 1,
            suffix: " s",
            ..Number::default()
        });

        form.section("ACCOUNTS LIST");
        let hint = "Show the badge next to accounts with the membership Roblox Plus.";
        form.setting(SHOWS_PLUS, true, "Roblox Plus Badge", hint);
        let hint = "Show the badge next to accounts with the older membership Roblox Premium.\n\
            Accounts that have both show the one of Roblox Plus.";
        if form.setting(SHOWS_PREMIUM, true, "Roblox Premium Badge", hint) == Some(true) {
            form.core.act(|app| app.core.complete_accounts());
        }
        let hint = "Check every saved account cookie with Roblox shortly after the app starts.\n\
            Turn this off to avoid the background requests. Takes effect on the next start.";
        form.setting("validate_cookies_on_startup", true, "Check Cookies on Startup", hint);
        form.number(Number {
            key: "cookie_validation_delay_seconds",
            caption: "Cookie Check Delay",
            hint: "Wait this long between accounts while checking cookies.\n\
                Raise it if Roblox rate limits the check. Takes effect on the next start.",
            default: 1.5,
            range: 0.5..=60.0,
            step: 0.5,
            decimals: 1,
            suffix: " s",
            ..Number::default()
        });
        form.number(Number {
            key: "import_browser_count",
            caption: "Import Browsers at Once",
            hint: "How many browser windows User:Pass import opens together.\n\
                Lower it on slower computers or if logins fail when many windows open.",
            default: 5.0,
            range: 1.0..=5.0,
            ..Number::default()
        });

        form.section("SYSTEM");
        let hint = "Automatically check GitHub for a newer version when the app launches.\n\
            An update window will appear if a newer release is found.";
        form.setting("check_updates_on_startup", true, "Check for Updates on Startup", hint);
        let caption = if self.checking { "Checking..." } else { "Check for Updates Now" };
        let hint = "Look for a newer version on GitHub right now, including one you skipped.";
        if form.wide_button(caption, |button| button.id("updates").enabled(!self.checking).tip(hint)).clicked() {
            form.core.act(App::check_for_updates);
        }
        form.number(Number {
            key: "log_retention_count",
            caption: "Log Files to Keep",
            hint: "Keep this many of the newest session, crash, hang and update logs.\n\
                Older ones are deleted when the application starts. Set to 0 to keep everything.",
            default: 20.0,
            range: 0.0..=1000.0,
            ..Number::default()
        });
        form.number(Number {
            key: "avatar_cache_days",
            caption: "Refresh Avatars After",
            hint: "Download an account's avatar again once the saved copy is this many days old.\n\
                Set to 0 to keep saved avatars forever. Applies the next time avatars load.",
            default: 7.0,
            range: 0.0..=365.0,
            suffix: " days",
            ..Number::default()
        });
        let hint = "Create (or remove) a Start Menu shortcut for this application.";
        self.switch(form, Place::StartMenu, "Add to Start Menu", hint);
        let hint = "Start Roblox Account Manager automatically when you sign in to Windows.\n\
            This creates a shortcut in your Windows Startup folder.";
        self.switch(form, Place::Startup, "Start with Windows", hint);

        form.section("RECENT GAMES");
        form.number(Number {
            key: "max_recent_games",
            caption: "Max Recent Games",
            hint: "How many recent games to keep in the history list.\nOlder entries are dropped automatically.",
            default: 10.0,
            range: 5.0..=50.0,
            width: 64.0,
            ..Number::default()
        });
    }

    fn switch(&mut self, form: &mut Form, place: Place, caption: &str, hint: &str) {
        let shortcut = self.shortcut(place);
        if let Some(on) = form.check_box(caption, shortcut.on, !shortcut.busy, hint) {
            *shortcut = Shortcut { on, busy: true };
            form.core.act(move |app| app.set_shortcut(place, on));
        }
    }
}
