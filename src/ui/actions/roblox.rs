//! What the Roblox section of the settings does.

use std::path::PathBuf;

use crate::features::limits;
use crate::core::Outcome;
use crate::features::grid;
use crate::features::roblox_settings::{RobloxSettings, State};
use crate::roblox::launch;
use crate::say;
use crate::ui::actions::tray::START_PAUSE;
use crate::ui::app::App;

const RETRY: &str = "grid keys";

impl App {
    /// Starts or stops the renaming of windows as the settings say.
    pub fn update_renamer(&mut self) {
        let on = self.core.settings.flag("rename_roblox_windows", false);
        if on { self.core.renamer.start() } else { self.core.renamer.stop() }
    }

    /// Starts or stops the reduction of memory as the settings say.
    pub fn update_ram_boost(&mut self) {
        let on = self.core.settings.flag("optimize_roblox_ram", false);
        if on { self.core.ram_boost.start() } else { self.core.ram_boost.stop() }
    }

    /// Hides the installers of Roblox or puts them back.
    pub fn set_installer_fix(&mut self, on: bool) {
        let work = if on { launch::quarantine_installers } else { launch::restore_installers };
        self.core.tasks.run("roblox installers", work, |_, ()| {});
    }

    /// Turns the limits on or off. They begin with what Roblox has now.
    pub fn set_limits(&mut self, on: bool) {
        self.core.save_setting(limits::ENABLED, on);
        if !on {
            return;
        }
        let service = self.core.roblox_settings.clone();
        let read = move || {
            let number = |key| service.value_now(key).and_then(|value| value.parse::<i64>().ok());
            [number("FramerateCap"), number("SavedQualityLevel")]
        };
        self.core.tasks.run("roblox limits", read, |app, values| {
            let settings = [(limits::FPS, limits::FPS_RANGE), (limits::GRAPHICS, limits::GRAPHICS_RANGE)];
            for ((key, range), value) in settings.into_iter().zip(values) {
                if app.core.settings.get(key).is_none()
                    && let Some(value) = value.filter(|value| range.contains(value))
                {
                    app.core.save_setting(key, value);
                }
            }
        });
    }

    /// Whether accounts are started with the lower limits. Turns the limits on when they are needed.
    pub fn set_low_performance(&mut self, names: &[String], low: bool) {
        let (key, value) = limits::change_low(&self.core.settings, names, low);
        self.core.save_setting(key, value);
        say!("[INFO] Low Performance {} for {}.", if low { "on" } else { "off" }, names.join(", "));
        if low && !self.core.settings.flag(limits::ENABLED, false) {
            self.set_limits(true);
            let text = "These accounts start with fewer frames per second and lower graphics from now on, the \
                        others keep what Roblox has now.\n\nThe values are in Settings > Roblox. Clients that are open keep theirs \
                        until they are started again.";
            self.core.show_info("Low Performance", text);
        }
    }

    pub fn set_window_grid(&mut self, on: bool) {
        self.update_grid_keys(0);
        if !on {
            say!("[Window Grid] Keybind disabled.");
        }
    }

    pub fn release_grid_keys(&mut self) {
        self.core.stop_timer(RETRY);
        self.core.grid_keys = None;
    }

    pub fn set_grid_keys(&mut self, keys: &str) {
        self.core.save_setting(grid::KEYS, keys);
        self.update_grid_keys(0);
    }

    /// Makes the keys of the window grid work as the settings say. Another program can have them for
    /// a moment when Windows has just started, so they are tried again some times.
    pub fn update_grid_keys(&mut self, tries: u32) {
        self.release_grid_keys();
        if !self.core.settings.flag(grid::ENABLED, false) {
            return;
        }
        let keys = grid::keys(&self.core.settings);
        let mut failure = match grid::register(&keys) {
            Ok(shortcut) => {
                self.core.grid_keys = Some(shortcut);
                return say!("[Window Grid] Keybind enabled: {keys}");
            }
            Err(failure) => failure,
        };
        say!("[Window Grid] {}: {}", failure.code, failure.message);
        if failure.code == grid::INVALID_KEYS {
            self.core.save_setting(grid::KEYS, grid::DEFAULT_KEYS);
            match grid::register(grid::DEFAULT_KEYS) {
                Ok(shortcut) => {
                    self.core.grid_keys = Some(shortcut);
                    say!("[Window Grid] Invalid keybind reset to {}.", grid::DEFAULT_KEYS);
                }
                Err(other) => failure = other,
            }
        }
        if self.core.grid_keys.is_none() {
            if tries > 0 {
                return self.core.restart_timer(RETRY, START_PAUSE, move |app| app.update_grid_keys(tries - 1));
            }
            self.core.save_setting(grid::ENABLED, false);
        }
        self.core.show_failure(&failure);
    }

    /// The keys of the window grid were pressed, in whatever program.
    pub fn arrange_windows(&mut self) {
        self.core.tasks.run("window grid", grid::arrange, |_, result| {
            if let Err(failure) = result {
                say!("[Window Grid] {}: {}", failure.code, failure.message);
                if !failure.detail.is_empty() {
                    say!("[Window Grid] {}", failure.detail);
                }
            }
        });
    }

    /// Works on the settings of Roblox in the background. `done` runs before a failure is shown.
    fn edit_roblox_settings<T: Send + 'static>(
        &mut self,
        moving: bool,
        work: impl FnOnce(&RobloxSettings) -> Outcome<T> + Send + 'static,
        done: impl FnOnce(&mut App, Outcome<T>) + Send + 'static,
    ) {
        if self.pages.settings.roblox.editor.is_busy() {
            return;
        }
        self.pages.settings.roblox.editor.start(moving);
        let service = self.core.roblox_settings.clone();
        self.core.tasks.run("roblox settings", move || work(&service), move |app, result| {
            let path = app.core.roblox_settings.path().to_string_lossy().into_owned();
            app.pages.settings.roblox.editor.finish(path);
            done(app, result);
        });
    }

    fn show_roblox_settings(&mut self, result: Outcome<State>, report: bool) {
        let failure = result.as_ref().err().cloned();
        self.pages.settings.roblox.editor.set(result.unwrap_or_default());
        if let Some(failure) = failure.filter(|_| report) {
            self.core.show_failure(&failure);
        }
    }

    pub fn load_roblox_settings(&mut self) {
        self.edit_roblox_settings(false, RobloxSettings::load, |app, result| app.show_roblox_settings(result, false));
    }

    /// Forgets changes that were not applied.
    pub fn reload_roblox_settings(&mut self) {
        self.edit_roblox_settings(false, RobloxSettings::reload, |app, result| app.show_roblox_settings(result, true));
    }

    pub fn apply_roblox_settings(&mut self) {
        self.edit_roblox_settings(false, RobloxSettings::apply, |app, result| match result {
            Ok(state) => app.pages.settings.roblox.editor.set(state),
            Err(failure) => app.core.show_failure(&failure),
        });
    }

    pub fn set_roblox_settings_file(&mut self, path: PathBuf) {
        self.edit_roblox_settings(true, move |service| service.set_path(&path), |app, result| match result {
            Ok(true) => app.edit_roblox_settings(false, RobloxSettings::load, |app, result| {
                app.show_roblox_settings(result, true);
            }),
            Ok(false) => {}
            Err(failure) => app.core.show_failure(&failure),
        });
    }

    pub fn change_roblox_setting(&mut self, key: &str, value: &str) {
        let result = self.core.roblox_settings.change(key, value);
        let failure = result.as_ref().err().cloned();
        self.pages.settings.roblox.editor.changed(key, result.ok());
        if let Some(failure) = failure {
            self.core.show_failure(&failure);
        }
    }

    pub fn set_roblox_auto_apply(&mut self, on: bool) {
        match self.core.roblox_settings.set_auto_apply(on) {
            Ok(()) => self.pages.settings.roblox.editor.set_auto_apply(on),
            Err(failure) => self.core.show_failure(&failure),
        }
    }

    /// Writes the values that are applied automatically. For the start of the program.
    pub fn apply_saved_roblox_settings(&mut self) {
        let service = self.core.roblox_settings.clone();
        self.core.tasks.run("roblox settings", move || service.apply_saved(), |app, result| match result {
            Ok(Some(state)) if app.pages.settings.roblox.editor.is_open() => {
                app.pages.settings.roblox.editor.set(state);
            }
            Ok(_) => {}
            Err(failure) => {
                say!("[ERROR] Roblox settings Auto Apply failed: {} {}", failure.code, failure.message);
                app.core.show_failure(&failure);
            }
        });
    }
}
