//! Adding, changing and removing accounts.

use std::path::Path;

use super::save_failed;
use crate::accounts::list;
use crate::core::Outcome;
use crate::features::cookies::{self, Status};
use crate::features::creator::CreatorOptions;
use crate::platform::files::FileRequest;
use crate::say;
use crate::ui::app::{App, Core};
use crate::ui::dialogs::{AccountCreator, ImportCookies, ImportPasswords, Input, Javascript, Note};
use crate::ui::pages::accounts::Copied;

impl Core {
    /// What is known about the cookie of an account.
    pub fn cookie_status(&self, username: &str, flagged: bool) -> String {
        let mut lines = Vec::new();
        if flagged {
            lines.push("Cookie validation received repeated unauthorized responses.".to_owned());
            lines.push("You can still try launching this account.".to_owned());
        }
        if let Some((status, at)) = self.cookies.last(username) {
            let label = match status {
                Status::Valid => "valid",
                Status::Invalid => "invalid",
                Status::Unknown => "could not verify",
            };
            lines.push(format!(
                "Last cookie check: {}, {label}",
                at.format("%H:%M:%S")
            ));
        }
        lines.join("\n")
    }

    /// Fills in what is missing for the accounts: pictures and Roblox Plus.
    pub fn complete_accounts(&self) {
        let tasks = self.tasks.clone();
        self.avatars.sync(move || tasks.refresh());
        let tasks = self.tasks.clone();
        self.plus.sync(move || tasks.refresh());
    }
}

impl App {
    fn account_added(&mut self, result: Outcome<String>) {
        match result {
            Ok(message) => {
                self.core.complete_accounts();
                if !message.is_empty() {
                    self.core.show_info("Account Added", message);
                }
            }
            Err(failure) => self.core.show_failure(&failure),
        }
    }

    /// Opens a browser to sign in. `javascript` runs on the page.
    pub fn add_account(&mut self, javascript: String) {
        let browsers = self.core.browsers.clone();
        self.core.tasks.run(
            "add account",
            move || browsers.add_account(&javascript),
            App::account_added,
        );
    }

    pub fn ask_for_cookies(&mut self) {
        self.core.open(ImportCookies::default());
    }

    pub fn import_cookies(&mut self, text: String) {
        let store = self.core.store.clone();
        self.core.tasks.run(
            "import cookies",
            move || cookies::import(&store, &text),
            App::account_added,
        );
    }

    pub fn ask_for_passwords(&mut self) {
        self.core.open(ImportPasswords::default());
    }

    pub fn import_passwords(&mut self, pairs: Vec<(String, String)>) {
        let browsers = self.core.browsers.clone();
        self.core.tasks.run(
            "import passwords",
            move || browsers.import(&pairs),
            App::account_added,
        );
    }

    pub fn ask_for_javascript(&mut self) {
        self.core.open(Javascript::default());
    }

    pub fn open_account_creator(&mut self) {
        self.core.open(AccountCreator::default());
    }

    pub fn create_accounts(&mut self, amount: usize, options: CreatorOptions) {
        let browsers = self.core.browsers.clone();
        self.core.tasks.run(
            "account creator",
            move || browsers.create(amount, &options),
            |app, result| match result {
                Ok(message) => {
                    app.core.complete_accounts();
                    app.core.show_info("Account Creator", message);
                }
                Err(failure) => app.core.show_failure(&failure),
            },
        );
    }

    pub fn refresh_accounts(&mut self) {
        self.core.complete_accounts();
    }

    /// Puts accounts in front of another one, or at the end of the visible ones.
    pub fn move_accounts(
        &mut self,
        moved: Vec<String>,
        before: Option<String>,
        visible: Vec<String>,
    ) {
        let order = self.core.store.names();
        let new_order = list::move_accounts(&order, &moved, before.as_deref(), &visible);
        if new_order == order {
            return;
        }
        if let Err(error) = self.core.store.reorder(&new_order) {
            say!("[WARNING] Could not save account order: {error}");
            return;
        }
        let Some(position) = new_order.iter().position(|name| moved.contains(name)) else {
            return;
        };
        match moved.as_slice() {
            [name] => say!("[INFO] Moved '{name}' to position {}.", position + 1),
            _ => say!(
                "[INFO] Moved {} accounts to position {}.",
                moved.len(),
                position + 1
            ),
        }
    }

    pub fn ask_to_remove_accounts(&mut self) {
        let Some(names) = self.selected_accounts("Please select an account to remove.") else {
            return;
        };
        let text = match names.as_slice() {
            [name] => format!("Remove account '{name}'? This cannot be undone."),
            _ => format!("Remove {} accounts? This cannot be undone.", names.len()),
        };
        self.core.ask("Confirm Removal", text, true, move |app| {
            for name in names {
                let error = match app.core.store.delete(&name) {
                    Ok(true) => continue,
                    Ok(false) => format!("Account '{name}' not found"),
                    Err(error) => error.to_string(),
                };
                app.core.show_error("Error", error);
            }
        });
    }

    pub fn ask_for_note(&mut self) {
        let hint = "Please select at least one account first.";
        let Some(names) = self.selected_accounts(hint) else {
            return;
        };
        let (label, note) = match names.as_slice() {
            [name] => (
                name.clone(),
                self.core
                    .store
                    .get(name)
                    .map(|account| account.note)
                    .unwrap_or_default(),
            ),
            _ => (format!("{} accounts", names.len()), String::new()),
        };
        self.core.open(Note::new(&label, note, move |app, note| {
            for name in &names {
                if let Err(error) = app.core.store.set_note(name, &note) {
                    say!("[WARNING] The note of {name} could not be saved: {error}");
                }
            }
            say!("[INFO] Note updated for {} account(s)", names.len());
        }));
    }

    pub fn check_cookies(&mut self, names: Vec<String>) {
        let tasks = self.core.tasks.clone();
        let count = names.len();
        let checked = names.clone();
        let done = move |results: Vec<Status>| {
            tasks.post(move |app| {
                app.core
                    .show_info("Cookie Check", describe_check(&checked, &results))
            });
        };
        let tasks = self.core.tasks.clone();
        if self
            .core
            .cookies
            .start(Some(names), move || tasks.refresh(), done)
        {
            say!("[INFO] Checking cookies for {count} account(s)...");
        } else {
            let text = "A cookie check is already running. Try again when it finishes.";
            self.core.show_info("Cookie Check Running", text);
        }
    }

    pub fn copy_accounts(&mut self, names: &[String], what: Copied) {
        let lines: Vec<String> = names
            .iter()
            .map(|name| {
                let account = self.core.store.get(name).unwrap_or_default();
                match what {
                    Copied::Username => name.clone(),
                    Copied::Password => account.password,
                    Copied::Both => format!("{name}:{}", account.password),
                    Copied::Cookie => account.cookie,
                }
            })
            .collect();
        let field = what.name();
        if let [name] = names {
            self.core.copy(lines.concat());
            say!("[INFO] Copied {field} for {name} to clipboard");
            return;
        }
        let request = FileRequest::save("Save Export", &format!("export_{field}.txt"))
            .filter("Text Files", &["txt"])
            .filter("All Files", &["*"]);
        self.core
            .choose_file(request, move |app, path| app.export_lines(&lines, &path));
    }

    fn export_lines(&mut self, lines: &[String], path: &Path) {
        if let Err(error) = std::fs::write(path, lines.join("\n")) {
            say!("[ERROR] Export failed: {error}");
            return;
        }
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        say!("[SUCCESS] Exported {} entries to {file}", lines.len());
        let text = format!(
            "Exported {} account(s) to:\n{}",
            lines.len(),
            path.display()
        );
        self.core.show_info("Export Done", text);
    }

    /// Shows why a group could not be saved.
    fn group_saved<T>(&mut self, result: std::io::Result<T>) -> Option<T> {
        result
            .map_err(|error| {
                let title = "Group Changes Could Not Be Saved";
                self.core
                    .show_failure(&save_failed("GROUP_SAVE_FAILED", title, error));
            })
            .ok()
    }

    pub fn ask_for_new_group(&mut self) {
        self.core
            .open(Input::new("New Group", "Group name:", "", |app, name| {
                let name = name.trim();
                if name.is_empty() {
                    return;
                }
                let result = app.core.groups.create(name);
                if app.group_saved(result) == Some(false) {
                    app.core
                        .show_error("Error", format!("Group '{name}' already exists."));
                }
            }));
    }

    pub fn ask_to_rename_group(&mut self, old: String) {
        let text = old.clone();
        self.core.open(Input::new(
            "Rename Group",
            "New name:",
            &text,
            move |app, name| {
                let name = name.trim();
                if name.is_empty() {
                    return;
                }
                let result = app.core.groups.rename(&old, name);
                match app.group_saved(result) {
                    Some(true) => {
                        if app.pages.accounts.group.as_ref() == Some(&old) {
                            app.pages.accounts.group = Some(name.to_owned());
                        }
                    }
                    Some(false) => app
                        .core
                        .show_error("Error", "Could not rename, name may already exist."),
                    None => {}
                }
            },
        ));
    }

    pub fn ask_to_delete_group(&mut self, name: String) {
        let text = format!("Delete group '{name}'?\nAccounts in this group will become ungrouped.");
        self.core.ask("Delete Group", text, true, move |app| {
            let result = app.core.groups.delete(&name);
            if app.group_saved(result).is_some() && app.pages.accounts.group.as_ref() == Some(&name)
            {
                app.pages.accounts.group = None;
            }
        });
    }

    pub fn assign_group(&mut self, names: &[String], group: Option<&str>) {
        for name in names {
            let result = self.core.groups.assign(name, group);
            if self.group_saved(result).is_none() {
                break;
            }
        }
    }
}

fn describe_check(names: &[String], results: &[Status]) -> String {
    if let ([name], [status]) = (names, results) {
        return match status {
            Status::Valid => format!("The cookie for {name} is valid."),
            Status::Invalid => format!("The cookie for {name} was rejected by Roblox."),
            Status::Unknown => {
                format!(
                    "The cookie for {name} could not be verified. Check the console for details."
                )
            }
        };
    }
    let count = |wanted: Status| results.iter().filter(|status| **status == wanted).count();
    format!(
        "Checked {} accounts.\n\nValid: {}\nInvalid: {}\nCould not verify: {}",
        names.len(),
        count(Status::Valid),
        count(Status::Invalid),
        count(Status::Unknown)
    )
}
