//! Keeps the program running next to the clock while its windows are hidden.

use crate::core::Failure;
use crate::platform::tray::{Tray, TrayError, TrayEvent};
use crate::say;
use crate::ui::app::App;
use crate::ui::main_window::TITLE;

pub const SETTING: &str = "hide_to_system_tray";

impl App {
    /// Shows or removes the icon and remembers the choice.
    pub fn set_tray(&mut self, on: bool) {
        if !on {
            self.tray = None;
            self.main.visible = true;
            return self.core.save_setting(SETTING, false);
        }
        if self.tray.is_none() {
            let tasks = self.core.tasks.clone();
            let tell = move |event| {
                tasks.post(move |app| match event {
                    TrayEvent::Show => app.show_windows(),
                    TrayEvent::Exit => app.exit(),
                });
            };
            let icon = Some(self.core.data_dir.join("icon.ico")).filter(|file| file.is_file());
            match Tray::new(TITLE, icon, tell) {
                Ok(tray) => self.tray = Some(tray),
                Err(error) => {
                    self.core.save_setting(SETTING, false);
                    return self.core.show_failure(&explain(error));
                }
            }
        }
        self.core.save_setting(SETTING, true);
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
    fn exit(&mut self) {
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
