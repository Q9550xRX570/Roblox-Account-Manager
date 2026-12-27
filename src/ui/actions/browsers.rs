//! The portable Chromium.

use crate::features::chromium;
use crate::say;
use crate::ui::app::App;

impl App {
    /// Asks which version is the newest, for the text at the button.
    pub fn check_chromium(&mut self) {
        let folder = self.core.data_dir.clone();
        self.core.tasks.run("chromium-status", move || chromium::status(&folder), |app, status| match status {
            Ok(status) => {
                app.pages.settings.misc.installed = status.installed;
                app.pages.settings.misc.chromium = Some(status);
            }
            Err(failure) => {
                say!("[WARNING] Chromium status check failed: {}: {}", failure.code, failure.detail);
            }
        });
    }

    pub fn download_chromium(&mut self) {
        let page = &mut self.pages.settings.misc;
        if page.download.is_some() {
            return;
        }
        let folder = self.core.data_dir.clone();
        let action = if page.installed { "Reinstall" } else { "Download" };
        say!("[INFO] {action} requested. Target: {}", chromium::program(&folder).display());
        page.download = Some((0, String::new()));
        let tasks = self.core.tasks.clone();
        let work = move || {
            let last = std::cell::RefCell::new((0, String::new()));
            let result = chromium::install(&folder, |percent, task| {
                let now = (percent, task.to_owned());
                if last.replace(now.clone()) != now {
                    tasks.post(move |app| app.pages.settings.misc.download = Some(now));
                }
            });
            (result, chromium::check(&folder).is_ok())
        };
        self.core.tasks.run("chromium-download", work, |app, (result, installed)| {
            app.pages.settings.misc.download = None;
            app.pages.settings.misc.installed = installed;
            match result {
                Ok(()) => {
                    say!("[INFO] Chromium download and extraction complete.");
                    app.check_chromium();
                }
                Err(failure) => {
                    say!("[ERROR] Chromium download failed: {}: {}", failure.code, failure.detail);
                    app.core.show_failure(&failure);
                }
            }
        });
    }
}
