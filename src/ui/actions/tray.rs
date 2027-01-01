//! Keeps the program running next to the clock while its windows are hidden.

use std::time::Duration;

use crate::core::language::{self, Language};
use crate::core::Failure;
use crate::platform::tray::{Tray, TrayError, TrayEvent};
use crate::say;
use crate::ui::app::App;
use crate::ui::main_window::TITLE;

pub const SETTING: &str = "hide_to_system_tray";
const RETRY: &str = "tray";

/// How often something is tried again that Windows refuses at the start, and the pause between.
pub const START_TRIES: u32 = 12;
pub const START_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 5000 });

impl App {
    /// Shows or removes the icon and remembers the choice.
    pub fn set_tray(&mut self, on: bool) {
        self.core.stop_timer(RETRY);
        if !on {
            self.tray = None;
            self.main.visible = true;
            return self.core.save_setting(SETTING, false);
        }
        let result = self.show_tray();
        self.core.save_setting(SETTING, result.is_ok());
        if let Err(error) = result {
            self.core.show_failure(&explain(error));
        }
    }

    /// Shows the icon at the start of the program. The clock may not be there yet when the program
    /// starts together with Windows, so the setting stays and it is tried again.
    pub fn start_tray(&mut self, tries: u32) {
        match self.show_tray() {
            Ok(()) => {}
            Err(_) if tries > 0 => {
                self.core.restart_timer(RETRY, START_PAUSE, move |app| app.start_tray(tries - 1));
            }
            Err(error) => self.core.show_failure(&explain(error)),
        }
    }

    fn show_tray(&mut self) -> Result<(), TrayError> {
        if self.tray.is_some() {
            return Ok(());
        }
        let tasks = self.core.tasks.clone();
        let tell = move |event| {
            tasks.post(move |app| match event {
                TrayEvent::Show => app.show_windows(),
                TrayEvent::Preset(name) => app.launch_preset(&name),
                TrayEvent::Exit => app.exit(),
            });
        };
        let icon = Some(self.core.data_dir.join("icon.ico")).filter(|file| file.is_file());
        self.tray = Some(Tray::new(TITLE, icon, self.preset_names(), tell)?);
        Ok(())
    }

    /// What the menu of the icon asks for when it opens.
    pub(super) fn preset_names(&self) -> impl Fn() -> Vec<String> + Send + 'static {
        let presets = self.core.presets.clone();
        let settings = self.core.settings.clone();
        move || {
            // The icon has its own thread, its menu asks for the language there.
            language::set(Language::load(&settings));
            presets.list().into_iter().map(|preset| preset.name).collect()
        }
    }

    /// The user started the program again while it is running.
    pub fn come_back(&mut self) {
        self.main.visible = true;
        self.bring_to_front();
    }

    /// The close button: hides the windows when there is another way back to them.
    pub fn close_main(&mut self) {
        if self.tray.is_some() {
            self.main.visible = false;
            say!("[INFO] Hidden to the system tray.");
        } else {
            self.exit();
        }
    }

    fn show_windows(&mut self) {
        if self.main.visible {
            self.bring_to_front();
        }
        self.main.visible = true;
    }

    /// Ends the program unless there are theme changes the user wants to keep.
    pub(super) fn exit(&mut self) {
        if self.theme_is_changed() {
            self.show_windows();
        }
        self.leave_theme(App::quit);
    }
}

fn explain(error: TrayError) -> Failure {
    match error {
        TrayError::Unavailable => Failure::new(
            "SYSTEM_TRAY_UNAVAILABLE",
            "System Tray Unavailable",
            "Windows did not provide a system tray for Roblox Account Manager.",
        ),
        TrayError::NoIcon => Failure::new(
            "SYSTEM_TRAY_SETUP_FAILED",
            "System Tray Setup Failed",
            "The application icon could not be loaded for the system tray.",
        ),
        TrayError::Failed(detail) => Failure::new(
            "SYSTEM_TRAY_SETUP_FAILED",
            "System Tray Setup Failed",
            "The system tray icon could not be created.",
        )
        .detail(detail),
    }
}
