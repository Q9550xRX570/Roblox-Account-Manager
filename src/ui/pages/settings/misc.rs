//! Browser, encryption and the saved data.

use crate::core::paths::Locations;
use crate::features::chromium;
use crate::ui::app::{App, Core};
use crate::ui::pages::form::{Form, GAP};
use crate::ui::style::style;
use crate::ui::widgets::{Look, area, button};

const BROWSERS: [(&str, &str, &str); 4] = [
    ("chrome", "Google Chrome", "Use Google Chrome. Google Chrome must be installed."),
    ("firefox", "Mozilla Firefox", "Use Mozilla Firefox. Mozilla Firefox must be installed."),
    ("edge", "Microsoft Edge", "Use Microsoft Edge. Microsoft Edge must be installed."),
    ("chromium", "Chromium", "Use the built-in Chromium. Download it with the button below."),
];

pub struct Misc {
    pub installed: bool,
    pub chromium: Option<chromium::Status>,
    /// Progress of the download.
    pub download: Option<(u8, String)>,
    /// Whether the folder with the data was chosen by the user.
    own_folder: bool,
}

impl Misc {
    pub fn new(core: &Core) -> Self {
        let locations = Locations::from_system();
        let default = locations.default_data_dir();
        Self {
            installed: chromium::check(&core.data_dir).is_ok(),
            chromium: None,
            download: None,
            own_folder: core.data_dir != default || locations.preferred_data_dir() != default,
        }
    }

    pub fn show(&mut self, form: &mut Form) {
        form.section("BROWSER ENGINE");
        form.about(
            "Supported browsers: Chrome, Firefox, Edge, and built-in Chromium. \
             Brave and Opera GX users should select Chromium.",
        );
        let saved = form.core.settings.text("browser_type");
        let picked = BROWSERS.iter().position(|(key, ..)| *key == saved).unwrap_or(0);
        for (index, (key, name, hint)) in BROWSERS.into_iter().enumerate() {
            if form.option(name, index == picked, hint) {
                form.core.save_setting("browser_type", key);
            }
        }
        let row = form.inner_row(32.0);
        if let Some((percent, task)) = &self.download {
            let caption = if task.is_empty() { format!("{percent}%") } else { task.clone() };
            let part = f32::from(*percent) / 100.0;
            button(&caption).enabled(false).progress(part).show(form.ui, row);
        } else {
            let caption = if self.installed { "Reinstall Chromium" } else { "Download Chromium" };
            let hint = self.chromium.as_ref().map_or_else(
                || {
                    "Download the latest portable Chromium.\n\
                     Reinstalling replaces the current Chromium folder with a clean copy."
                        .to_owned()
                },
                chromium::Status::describe,
            );
            if form.button_at(row, caption, |button| button.tip(&hint)).clicked() {
                form.core.act(App::download_chromium);
            }
        }

        form.section("ENCRYPTION");
        let hint = "Change between hardware-based, password-based and no encryption.\n\
            Your accounts are kept.";
        if form.wide_button("Switch Encryption Method", |button| button.tip(hint)).clicked() {
            form.core.act(App::ask_for_encryption);
        }

        form.section("DATA");
        let row = form.row(17.0);
        form.caption(row, "Data Folder", "");
        let row = form.row(34.0);
        let mut folder = form.core.data_dir.display().to_string();
        let hint = folder.clone();
        form.field(row, "data folder", &mut folder, |field| field.read_only().tip(&hint));
        let row = form.row(32.0);
        let half = ((row.width() - GAP) / 2.0).floor();
        let left = area(row.min.x, row.min.y, half, 32.0);
        if form.button_at(left, "Choose Folder", |button| button).clicked() {
            form.core.act(App::choose_data_folder);
        }
        let right = row.with_min_x(left.max.x + GAP);
        if form.button_at(right, "Use LocalAppData", |button| button.enabled(self.own_folder)).clicked() {
            form.core.act(|app| app.switch_data_folder(None));
        }
        let hint = "Save all accounts to a file protected by a password you choose.\n\
            Use it to back up your accounts or to move them to another computer.";
        if form.wide_button("Export Accounts", |button| button.tip(hint)).clicked() {
            form.core.act(App::export_accounts);
        }
        let hint = "Add the accounts from a file made with Export Accounts.\n\
            You can choose whether accounts that already exist are replaced.";
        if form.wide_button("Import Accounts", |button| button.tip(hint)).clicked() {
            form.core.act(App::choose_backup);
        }
        let folder = form.core.auto_backup.folder();
        let hint = "Save the accounts once a day to a folder you choose, protected by a password.\n\
            Only when they have changed. The newest five backups are kept.";
        if let Some(on) = form.check_box("Automatic Backup", folder.is_some(), true, hint) {
            form.core.act(move |app| app.set_auto_backup(on));
        }
        if let Some(folder) = folder {
            let problem = form.core.backup_problem.clone();
            if problem.is_empty() {
                let day = form.core.auto_backup.last_day().unwrap_or_default();
                form.about_option(&format!("Last one: {day}, in {}", folder.display()));
            } else {
                form.words(&format!("The last one did not work: {problem}"), style().warning);
            }
        }
        let hint = "Permanently delete all saved accounts, settings, and cached data.\nThis action cannot be undone.";
        if form.wide_button("Wipe All Data", |button| button.look(Look::Erase).tip(hint)).clicked() {
            form.core.act(App::ask_to_wipe);
        }
    }
}
