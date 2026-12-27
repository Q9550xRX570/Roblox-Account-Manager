//! What the general settings change outside of the settings file.

use crate::core::APP_VERSION;
use crate::features::shortcuts::Place;
use crate::features::updater;
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::Update;

impl App {
    /// Looks for a newer version when the program starts, unless the user does not want it.
    pub fn check_for_updates_at_start(&mut self) {
        if !self.core.settings.flag("check_updates_on_startup", true) {
            return;
        }
        self.core
            .tasks
            .run("update check", updater::latest_release, |app, release| {
                let release = match release {
                    Ok(release) => release,
                    Err(failure) => return say!("[INFO] Update check failed: {}", failure.detail),
                };
                let skipped = app.core.settings.text("skipped_update_version");
                let new = |release: &updater::Release| {
                    updater::is_newer(APP_VERSION, &release.version) && release.version != skipped
                };
                if let Some(release) = release.filter(new) {
                    app.core.open(Update::new(release));
                }
            });
    }

    /// Looks for a newer version now and tells the user what was found.
    pub fn check_for_updates(&mut self) {
        self.pages.settings.general.checking = true;
        self.core
            .tasks
            .run("update check", updater::latest_release, |app, release| {
                app.pages.settings.general.checking = false;
                match release {
                    Err(failure) => app.core.show_failure(&failure),
                    Ok(Some(release)) if updater::is_newer(APP_VERSION, &release.version) => {
                        app.core.open(Update::new(release));
                    }
                    Ok(_) => {
                        let text = format!("You are running the latest version (v{APP_VERSION}).");
                        app.core.show_info("Up to Date", text);
                    }
                }
            });
    }

    /// Creates or removes a shortcut. The check box waits until Windows is done.
    pub fn set_shortcut(&mut self, place: Place, on: bool) {
        let shortcuts = self.core.shortcuts.clone();
        self.core.tasks.run(
            "shortcut",
            move || shortcuts.set(place, on),
            move |app, result| {
                let shortcut = app.pages.settings.general.shortcut(place);
                shortcut.busy = false;
                shortcut.on = on == result.is_ok();
                let on = shortcut.on;
                if place == Place::Startup {
                    app.core.save_setting("start_with_windows", on);
                }
                match (result, place) {
                    (Err(failure), _) => app.core.show_failure(&failure),
                    (_, Place::Startup) => say!(
                        "[INFO] Start with Windows {}",
                        if on { "enabled" } else { "disabled" }
                    ),
                    (_, Place::StartMenu) => {
                        say!(
                            "[INFO] Start Menu shortcut {}",
                            if on { "created" } else { "removed" }
                        );
                    }
                }
            },
        );
    }
}
