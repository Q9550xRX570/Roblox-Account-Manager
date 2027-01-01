//! Encryption, backups and the folder with the data.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::accounts::encryption::Method;
use crate::core::paths::Locations;
use crate::features::{backup, profile};
use crate::platform::files::FileRequest;
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::{Choice, Input, Message};
use crate::ui::pages::setup::SetupPage;
use crate::ui::style::Interface;

/// The timer of the automatic backup. The start of the program is busy enough without it.
pub(super) const BACKUP: &str = "auto backup";
pub(super) const BACKUP_START: Duration = Duration::from_secs(60);
const BACKUP_PAUSE: Duration = Duration::from_secs(30 * 60);

const ALL_FILES: (&str, &[&str]) = ("All files", &["*"]);
const BACKUPS: (&str, &[&str]) = ("Account backup", &["rambak"]);
const METHODS: [Method; 3] = [Method::Hardware, Method::Password, Method::None];

fn label(method: Method) -> &'static str {
    match method {
        Method::Hardware => "Hardware",
        Method::Password => "Password",
        Method::None => "No Encryption",
    }
}

impl App {
    /// The first choice of the interface. The accounts come next when they are not protected yet.
    pub fn choose_interface(&mut self, interface: Interface) {
        self.set_interface(interface);
        if self.core.store.config.is_setup_complete() {
            self.finish_setup();
        } else {
            self.pages.setup.ask_for_encryption();
        }
    }

    /// Changes the encryption in the background, reading the hardware can take seconds.
    fn encrypt(
        &mut self,
        method: Method,
        password: Option<String>,
        done: impl FnOnce(&mut App, Result<(), String>) + Send + 'static,
    ) {
        if self.core.encrypting {
            return;
        }
        self.core.encrypting = true;
        let store = self.core.store.clone();
        let work = move || store.switch_encryption(method, password.as_deref());
        self.core.tasks.run("encryption", work, |app, result| {
            app.core.encrypting = false;
            done(app, result);
        });
    }

    /// The first choice of an encryption. Opens the other pages when it worked.
    pub fn set_up(&mut self, method: Method, password: Option<String>) {
        self.encrypt(method, password, move |app, result| app.was_set_up(method, result));
    }

    fn was_set_up(&mut self, method: Method, result: Result<(), String>) {
        let (name, text) = match method {
            Method::Hardware => (
                "Hardware",
                "Hardware-based encryption is now active.\nYour accounts will be encrypted automatically.",
            ),
            _ => (
                "Password",
                "Password encryption is now active.\nKeep your password safe, there is no recovery method.",
            ),
        };
        if let Err(error) = result {
            return self.core.show_error(&format!("Could Not Enable {name} Encryption"), error);
        }
        self.pages.setup = SetupPage::new(&self.core);
        self.finish_setup();
        if method != Method::None {
            self.core.show_info(&format!("{name} Encryption Enabled"), text);
        }
    }

    pub fn ask_for_encryption(&mut self) {
        let now = self.core.store.encryption_method();
        let others: Vec<Method> = METHODS.into_iter().filter(|method| *method != now).collect();
        let text = format!("Current method: {}\nChoose the new encryption method:", label(now));
        let options = others.iter().map(|method| label(*method).to_owned()).collect();
        self.core.open(Choice::new("Switch Encryption Method", &text, options, 0, move |app, index| {
            match others[index] {
                Method::Password => app.ask_for_new_password(),
                method => app.confirm_encryption(method, None),
            }
        }));
    }

    fn ask_for_new_password(&mut self) {
        let label = "Enter new password (min. 8 characters):";
        let question = Input::new("Set Password", label, "", |app, password| {
            if password.chars().count() < 8 {
                let text = "Password must be at least 8 characters.";
                return app.core.open(Message::warning("Invalid Password", text).then(Self::ask_for_new_password));
            }
            let again = Input::new("Confirm Password", "Confirm new password:", "", move |app, again| {
                if again != password {
                    let warning = Message::warning("Password Mismatch", "Passwords do not match.");
                    return app.core.open(warning.then(Self::ask_for_new_password));
                }
                app.confirm_encryption(Method::Password, Some(password));
            });
            app.core.open(again.secret());
        });
        self.core.open(question.secret());
    }

    fn confirm_encryption(&mut self, method: Method, password: Option<String>) {
        let switch = move |app: &mut Self| {
            app.encrypt(method, password, move |app, result| {
                if let Err(error) = result {
                    return app.core.show_error("Error", format!("Failed to switch encryption method:\n{error}"));
                }
                let text = format!("Encryption method switched to {}.", label(method));
                app.core.show_info("Encryption Switched", text);
            });
        };
        self.core.open(if method == Method::None {
            let text = "Your account data will be stored in plain text.\n\
                Anyone with access to your files can read your cookies.\n\n\
                Are you sure you want to continue without encryption?";
            Message::warn_and_ask("No Encryption", text, switch)
        } else {
            let text = format!(
                "Switch encryption to {}?\nYour existing accounts will be re-encrypted in place.",
                label(method)
            );
            Message::question("Switch Encryption Method", text, true, switch)
        });
    }

    pub fn choose_data_folder(&mut self) {
        let request = FileRequest::folder("Choose Data Folder").start_in(&self.core.data_dir);
        self.core.choose_file(request, |app, folder| app.switch_data_folder(Some(folder)));
    }

    /// Uses another folder from now on, or the normal one. The program starts again for it.
    pub fn switch_data_folder(&mut self, folder: Option<PathBuf>) {
        self.leave_theme(move |app| {
            match Locations::from_system().set_preferred_data_dir(folder.as_deref()) {
                Ok(()) => {
                    app.forgets_data_dir = true;
                    app.restart();
                }
                Err(error) => app.core.show_error("Could Not Set Data Folder", error),
            }
        });
    }

    pub fn export_accounts(&mut self) {
        if self.core.store.is_empty() {
            return self.core.show_error("Export Accounts", "There are no saved accounts to export.");
        }
        let request = FileRequest::save("Export Accounts", "RAM-accounts.rambak").filter(BACKUPS.0, BACKUPS.1);
        self.core.choose_file(request.filter(ALL_FILES.0, ALL_FILES.1), Self::ask_for_export_password);
    }

    fn ask_for_export_password(&mut self, path: PathBuf) {
        let question = Input::new("Accounts Backup", "Backup password:", "", move |app, password| {
            let again = Input::new("Accounts Backup", "Repeat the password:", "", move |app, again| {
                if again != password {
                    let warning = Message::warning("Password Mismatch", "Passwords do not match.");
                    return app.core.open(warning.then(move |app| app.ask_for_export_password(path)));
                }
                app.export_accounts_to(path, password);
            });
            app.core.open(again.secret());
        });
        self.core.open(question.secret());
    }

    fn export_accounts_to(&mut self, path: PathBuf, password: String) {
        let store = self.core.store.clone();
        let work = move || (backup::export(&store, &path, &password), path);
        self.core.tasks.run("backup", work, |app, (result, path)| match result {
            Ok(count) => {
                say!("[INFO] Exported {count} account(s) to {}", path.display());
                let text = format!(
                    "Exported {count} account(s).\n\nKeep the file and its password safe. \
                     Anyone with both can sign in to these accounts."
                );
                app.core.show_info("Export Accounts", text);
            }
            Err(failure) => app.core.show_failure(&failure),
        });
    }

    /// Asks where automatic backups go and for their password, or turns them off.
    pub fn set_auto_backup(&mut self, on: bool) {
        if on {
            let request = FileRequest::folder("Choose the Folder for Backups");
            return self.core.choose_file(request, Self::ask_for_backup_password);
        }
        self.core.backup_problem.clear();
        if let Err(failure) = self.core.auto_backup.turn_off() {
            self.core.show_failure(&failure);
        }
    }

    fn ask_for_backup_password(&mut self, folder: PathBuf) {
        let label = "Password for the backups (min. 8 characters):";
        let question = Input::new("Automatic Backup", label, "", move |app, password| {
            let again = Input::new("Automatic Backup", "Repeat the password:", "", move |app, again| {
                if again != password {
                    let warning = Message::warning("Password Mismatch", "Passwords do not match.");
                    return app.core.open(warning.then(move |app| app.ask_for_backup_password(folder)));
                }
                let backups = app.core.auto_backup.clone();
                let work = move || backups.turn_on(&folder, &password);
                app.core.tasks.run("auto backup", work, |app, result| match result {
                    Ok(()) => {
                        let text = "The first backup is saved. From now on there is one each day when they have \
                                    changed, the newest five are kept.\n\nRemember the password. It is needed to open \
                                    a backup with Import Accounts, and nobody can restore it.";
                        app.core.backup_problem.clear();
                        app.core.show_info("Automatic Backup", text);
                    }
                    Err(failure) => app.core.show_failure(&failure),
                });
            });
            app.core.open(again.secret());
        });
        self.core.open(question.secret());
    }

    /// Makes a backup when it is time, and looks again later.
    pub(super) fn back_up(&mut self) {
        self.core.restart_timer(BACKUP, BACKUP_PAUSE, Self::back_up);
        if self.core.auto_backup.folder().is_none() {
            return;
        }
        let backups = self.core.auto_backup.clone();
        let work = move || backups.run(chrono::Local::now().naive_local());
        self.core.tasks.run("auto backup", work, |app, result| match result {
            Ok(true) => app.core.backup_problem.clear(),
            Ok(false) => {}
            // The folder can be on a drive that comes back, so it stays on and is tried again.
            Err(failure) => {
                say!("[WARNING] Automatic backup: {} {}", failure.code, failure.message);
                app.core.backup_problem = failure.message;
            }
        });
    }

    pub fn choose_backup(&mut self) {
        let request = FileRequest::open("Import Accounts").filter(BACKUPS.0, BACKUPS.1);
        self.core.choose_file(request.filter(ALL_FILES.0, ALL_FILES.1), |app, path| {
            let question = Input::new("Accounts Backup", "Backup password:", "", move |app, password| {
                let text = "Replace accounts that already exist with the ones from the backup?\n\n\
                    Choose No to keep your current accounts and only add new ones.";
                let import = move |app: &mut Self, replace| app.import_accounts(&path, &password, replace);
                app.core.open(Message::yes_no_cancel("Import Accounts", text, import));
            });
            app.core.open(question.secret());
        });
    }

    fn import_accounts(&mut self, path: &Path, password: &str, replace: bool) {
        let (store, path, password) = (self.core.store.clone(), path.to_owned(), password.to_owned());
        let work = move || (backup::import(&store, &path, &password, replace), path);
        self.core.tasks.run("backup", work, |app, (result, path)| match result {
            Ok(text) => {
                say!("[INFO] Imported accounts from {}: {text}", path.display());
                app.core.complete_accounts();
                app.core.show_info("Import Accounts", text);
            }
            Err(failure) => app.core.show_failure(&failure),
        });
    }

    pub fn ask_to_wipe(&mut self) {
        let text = "This will permanently delete ALL saved accounts, settings,\n\
            and cached data. This action CANNOT be undone.\n\n\
            Are you absolutely sure?";
        self.core.open(Message::warn_and_ask("Wipe All Data", text, |app| {
            // Nothing may write to the folder any more.
            app.stop_services();
            if let Some(thread) = app.core.appearance.background.stop() {
                let _ = thread.join();
            }
            let folder = app.core.data_dir.clone();
            app.core.tasks.run("wipe", move || profile::wipe(&folder), |app, result| {
                app.core.open(match result {
                    Ok(()) => Message::information("Done", "All data wiped. The application will now close.")
                        .then(Self::quit),
                    Err(error) => Message::error("Error", format!("Wipe failed:\n{error}")),
                });
            });
        }));
    }

    fn finish_setup(&mut self) {
        let first = self.main.first_page();
        self.open_page(first);
    }
}

