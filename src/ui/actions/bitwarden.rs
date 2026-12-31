//! Passwords from and for Bitwarden.

use serde_json::Value;

use super::save_failed;
use crate::features::bitwarden::{self, Login, Saved};
use crate::platform::files::FileRequest;
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::{BitwardenLogins, Input};

impl App {
    /// Runs `then` with the open vault. Asks for the program and the master password when they are needed.
    fn with_bitwarden(&mut self, then: impl FnOnce(&mut App) + Send + 'static) {
        if self.core.bitwarden.program().is_none() {
            let text = "This needs the free command line program of Bitwarden (bw), which was not found.\n\nIt is on \
                        bitwarden.com under Download. Do you have it already and want to choose the file?";
            return self.core.ask("Bitwarden Not Found", text, true, |app| {
                let request =
                    FileRequest::open("Choose bw").filter("Bitwarden", &["exe", "cmd"]).filter("All Files", &["*"]);
                app.core.choose_file(request, move |app, path| {
                    app.core.save_setting(bitwarden::PROGRAM, path.display().to_string());
                    app.with_bitwarden(then);
                });
            });
        }
        if self.core.bitwarden.is_open() {
            return then(self);
        }
        let input = Input::new("Open Bitwarden", "Master password, it is not saved:", "", move |app, password| {
            if password.is_empty() {
                return;
            }
            let vault = app.core.bitwarden.clone();
            app.core.tasks.run(
                "bitwarden",
                move || vault.unlock(&password),
                move |app, result| match result {
                    Ok(()) => then(app),
                    Err(failure) => app.core.show_failure(&failure),
                },
            );
        });
        self.core.open(input.secret());
    }

    /// Shows the Roblox entries of Bitwarden.
    pub fn open_bitwarden(&mut self) {
        self.with_bitwarden(|app| {
            let vault = app.core.bitwarden.clone();
            app.core.tasks.run(
                "bitwarden",
                move || vault.logins(),
                |app, result| match result {
                    Ok(logins) if logins.is_empty() => {
                        let text = "Bitwarden has no entries with a name and a password for roblox.com.";
                        app.core.show_info("Bitwarden", text);
                    }
                    Ok(logins) => app.core.open(BitwardenLogins::new(logins)),
                    Err(failure) => app.core.show_failure(&failure),
                },
            );
        });
    }

    /// Saves the passwords of accounts in Bitwarden.
    pub fn save_to_bitwarden(&mut self, names: &[String]) {
        let accounts: Vec<(String, String)> = names
            .iter()
            .filter_map(|name| self.core.store.get(name))
            .filter(|account| !account.password.is_empty())
            .map(|account| (account.username, account.password))
            .collect();
        if accounts.is_empty() {
            let text = "The program does not know the password of the selected accounts. It only knows passwords that \
                        were typed or imported here.";
            return self.core.show_error("No Password Saved", text);
        }
        let text = format!(
            "Save the password of {} account(s) in Bitwarden?\n\nWhere Bitwarden has an entry with the same username, \
             its password is replaced.",
            accounts.len()
        );
        self.core.ask("Save to Bitwarden", text, true, move |app| {
            app.with_bitwarden(move |app| {
                let vault = app.core.bitwarden.clone();
                app.core.tasks.run(
                    "bitwarden",
                    move || vault.save(&accounts),
                    |app, result| match result {
                        Ok(Saved { created, changed, same }) => {
                            let text = format!("{created} added, {changed} changed, {same} were the same already.");
                            app.core.show_info("Saved to Bitwarden", text);
                        }
                        Err(failure) => app.core.show_failure(&failure),
                    },
                );
            });
        });
    }

    /// Gives accounts of the program the passwords from Bitwarden.
    pub fn take_passwords(&mut self, logins: &[Login]) {
        let result = self.core.store.change(|accounts| {
            let mut count = 0;
            for login in logins {
                let account = accounts.iter_mut().find(|(name, _)| name.eq_ignore_ascii_case(&login.username));
                if let Some((_, Value::Object(record))) = account {
                    record.insert("password".into(), login.password.clone().into());
                    count += 1;
                }
            }
            count
        });
        match result {
            Ok(0) => {
                let text = "None of these is an account of the program. Use Sign In to add them.";
                self.core.show_info("Bitwarden", text);
            }
            Ok(count) => {
                say!("[INFO] Took {count} password(s) from Bitwarden");
                self.core.show_info("Bitwarden", format!("{count} account(s) have the password from Bitwarden now."));
            }
            Err(error) => {
                self.core.show_failure(&save_failed("PASSWORDS_SAVE_FAILED", "Passwords Could Not Be Saved", error));
            }
        }
    }
}
