//! Notifications of Windows.

use std::time::Duration;

use crate::core::language::shown;
use crate::features::notices::{Notice, SETTING};
use crate::platform::tray::{Tray, TrayEvent};
use crate::say;
use crate::ui::app::App;
use crate::ui::main_window::TITLE;

/// Problems often come together, for example when the internet is back.
const COLLECT: Duration = Duration::from_millis(1500);
/// How long an icon that is only there for a notification stays.
const SHOWN: Duration = Duration::from_secs(20);

impl App {
    pub fn notice(&mut self, notice: Notice) {
        if self.core.settings.flag(SETTING, false) && self.core.notices.add(notice) {
            self.core.restart_timer("notices", COLLECT, App::show_notices);
        }
    }

    fn show_notices(&mut self) {
        if let Some([title, text]) = self.core.notices.take() {
            self.notify(&title, &text);
        }
    }

    /// Windows only shows notifications of programs with an icon next to the clock.
    pub fn notify(&mut self, title: &str, text: &str) {
        if let Some(tray) = &self.tray {
            return tray.notify(&shown(title), &shown(text));
        }
        if self.notice_icon.is_none() {
            let tasks = self.core.tasks.clone();
            let tell = move |event| {
                tasks.post(move |app| match event {
                    TrayEvent::Preset(name) => app.launch_preset(&name),
                    TrayEvent::Exit => app.exit(),
                    TrayEvent::Show => app.come_back(),
                });
            };
            let icon = Some(self.core.data_dir.join("icon.ico")).filter(|file| file.is_file());
            match Tray::new(TITLE, icon, self.preset_names(), tell) {
                Ok(tray) => self.notice_icon = Some(tray),
                Err(error) => return say!("[WARNING] The notification could not be shown: {error:?}"),
            }
        }
        if let Some(tray) = &self.notice_icon {
            tray.notify(title, text);
        }
        self.core.restart_timer("notice icon", SHOWN, |app| app.notice_icon = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::headless::testing;

    #[test]
    fn nothing_is_collected_unless_the_user_wants_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        let notice = Notice::Stopped { account: "A".into(), reason: "max retries".into() };
        stage.app.notice(notice.clone());
        assert_eq!(stage.app.core.notices.take(), None);
        stage.app.core.save_setting(SETTING, true);
        stage.app.notice(notice);
        assert_eq!(stage.app.core.notices.take().unwrap()[1], "A is not watched any more: max retries.");
    }
}
