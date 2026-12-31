//! Saves the accounts to a folder the user has chosen, once a day when something has changed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{Local, NaiveDateTime};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::backup;
use crate::accounts::AccountStore;
use crate::core::file::Stored;
use crate::core::{Failure, Outcome};
use crate::platform::{protect, unprotect};
use crate::say;

pub const FILE: &str = "auto_backup.json";
/// Older backups are deleted.
const KEPT: usize = 5;

/// Empty while automatic backups are off.
#[derive(Clone, Debug, Default, PartialEq)]
struct Config {
    folder: String,
    /// Only the Windows account that has saved it can read it.
    password: String,
    /// The day of the last backup, and a checksum of its accounts.
    day: String,
    checksum: String,
    /// Names of the backups this program has made, oldest first. Nothing else is ever deleted.
    files: Vec<String>,
}

impl Config {
    fn read(data: Value) -> Option<Self> {
        let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
        let files = data["files"].as_array().into_iter().flatten().filter_map(Value::as_str);
        // A name with a path in it could belong to anything.
        let files = files.filter(|name| Path::new(name).file_name().is_some_and(|file| file == *name));
        data.is_object().then(|| Self {
            folder: text("folder"),
            password: text("password"),
            day: text("day"),
            checksum: text("checksum"),
            files: files.map(str::to_owned).collect(),
        })
    }

    fn write(&self) -> Value {
        json!({
            "folder": self.folder,
            "password": self.password,
            "day": self.day,
            "checksum": self.checksum,
            "files": self.files,
        })
    }
}

pub struct AutoBackup {
    store: Arc<AccountStore>,
    config: Stored<Config>,
    /// Two backups at once would delete too much.
    turn: Mutex<()>,
}

fn not_saved(error: io::Error) -> Failure {
    let text = "Check that the application data folder is writable and try again.";
    Failure::new("AUTO_BACKUP_SETTINGS_FAILED", "Automatic Backup Could Not Be Changed", text).detail(error)
}

impl AutoBackup {
    pub fn open(data_dir: &Path, store: Arc<AccountStore>) -> Self {
        let config = Stored::open(data_dir.join(FILE), ".auto_backup.", Config::read, Config::write);
        Self { store, config, turn: Mutex::default() }
    }

    /// Where the backups go, nothing while they are off.
    pub fn folder(&self) -> Option<PathBuf> {
        self.config.with(|config| (!config.folder.is_empty()).then(|| PathBuf::from(&config.folder)))
    }

    /// The day of the last one, for example `2026-12-31`.
    pub fn last_day(&self) -> Option<String> {
        self.config.with(|config| Some(config.day.clone()).filter(|day| !day.is_empty()))
    }

    /// Turns them on and makes the first one.
    pub fn turn_on(&self, folder: &Path, password: &str) -> Outcome {
        let protected = protect(password.as_bytes()).map_err(|error| {
            let text = "Windows could not protect the password of the backups.";
            Failure::new("AUTO_BACKUP_PASSWORD_FAILED", "Password Could Not Be Saved", text).detail(error)
        })?;
        // The password is tried before anything is saved.
        let now = Local::now().naive_local();
        let config = Config {
            folder: folder.to_string_lossy().into_owned(),
            password: BASE64.encode(protected),
            ..Config::default()
        };
        let config = self.save(config, password, now)?;
        self.config.change(|saved| *saved = config).map_err(not_saved)
    }

    pub fn turn_off(&self) -> Outcome {
        self.config.change(|config| *config = Config::default()).map_err(not_saved)
    }

    /// Makes a backup when none was made today and the accounts have changed. Returns whether it did.
    pub fn run(&self, now: NaiveDateTime) -> Outcome<bool> {
        let config = self.config.get();
        if config.folder.is_empty() || config.day == now.format("%Y-%m-%d").to_string() {
            return Ok(false);
        }
        if self.store.is_empty() || config.checksum == self.checksum() {
            return Ok(false);
        }
        let password = BASE64.decode(&config.password).map_err(io::Error::other).and_then(|bytes| unprotect(&bytes));
        let password = password.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).map_err(|error| {
            let text = "The password of the automatic backup can only be read with the Windows account that has saved \
                        it. Turn the backup off and on again.";
            Failure::new("AUTO_BACKUP_PASSWORD_UNREADABLE", "Automatic Backup Needs Its Password", text).detail(error)
        })?;
        let before = config.password.clone();
        let config = self.save(config, &password, now)?;
        // The user can have turned it off meanwhile.
        let keep = |saved: &mut Config| {
            if saved.password == before {
                *saved = config;
            }
        };
        self.config.change(keep).map_err(not_saved)?;
        Ok(true)
    }

    fn checksum(&self) -> String {
        let accounts = Value::Object(self.store.records()).to_string();
        Sha256::digest(accounts.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Writes a backup and deletes old ones. Returns what has to be remembered.
    fn save(&self, mut config: Config, password: &str, now: NaiveDateTime) -> Outcome<Config> {
        let _turn = self.turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let checksum = self.checksum();
        let folder = PathBuf::from(&config.folder);
        // It is not created again, a drive can be missing.
        if !folder.is_dir() {
            let text = format!("The folder for the backups was not found: {}", folder.display());
            return Err(Failure::new("AUTO_BACKUP_FOLDER_MISSING", "Backup Folder Not Found", text));
        }
        let name = format!("RAM-accounts {}.rambak", now.format("%Y-%m-%d %H-%M-%S"));
        let count = backup::export(&self.store, &folder.join(&name), password)?;
        say!("[INFO] Automatic backup of {count} account(s): {name}");
        config.files.push(name);
        (config.day, config.checksum) = (now.format("%Y-%m-%d").to_string(), checksum);
        while config.files.len() > KEPT {
            let old = config.files.remove(0);
            if let Err(error) = fs::remove_file(folder.join(&old))
                && error.kind() != io::ErrorKind::NotFound
            {
                say!("[WARNING] The old backup {old} could not be deleted: {error}");
            }
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::accounts::store::testing::store;

    fn day(day: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 1, day).unwrap().and_hms_opt(8, 0, 0).unwrap()
    }

    #[test]
    fn a_changed_store_is_saved_once_a_day() {
        let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let store = store(data.path());
        let backups = AutoBackup::open(data.path(), store.clone());
        assert_eq!(backups.run(day(1)), Ok(false), "off at first");
        assert_eq!(backups.turn_on(folder.path(), "short").unwrap_err().code, "BACKUP_PASSWORD_TOO_SHORT");
        assert_eq!(backups.folder(), None);
        backups.turn_on(folder.path(), "long enough").unwrap();
        fs::write(folder.path().join("RAM-accounts mine.rambak"), "x").unwrap();
        assert_eq!(backups.run(day(1)), Ok(false), "nothing has changed");
        for number in 2..9 {
            store.set_note("A", &number.to_string()).unwrap();
            // It works after the next start as well.
            let backups = AutoBackup::open(data.path(), store.clone());
            assert_eq!(backups.run(day(number)), Ok(true));
            store.set_note("B", &number.to_string()).unwrap();
            assert_eq!(backups.run(day(number)), Ok(false), "once a day");
        }
        let mut files: Vec<String> =
            fs::read_dir(folder.path()).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files.len(), KEPT + 1, "{files:?}");
        assert_eq!(files[0], "RAM-accounts 2026-01-04 08-00-00.rambak");
        assert_eq!(files[KEPT], "RAM-accounts mine.rambak");
        backup::import(&store, &folder.path().join(&files[KEPT - 1]), "long enough", true).unwrap();
        assert_eq!(store.get("A").unwrap().note, "8");

        let saved = fs::read_to_string(data.path().join(FILE)).unwrap();
        assert!(!saved.contains("long enough"));
        backups.turn_off().unwrap();
        assert!(!fs::read_to_string(data.path().join(FILE)).unwrap().contains("RAM-accounts"));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), KEPT + 1, "backups stay");
    }

    #[test]
    fn a_missing_folder_changes_nothing() {
        let (data, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let store = store(data.path());
        let backups = AutoBackup::open(data.path(), store.clone());
        backups.turn_on(folder.path(), "long enough").unwrap();
        store.set_note("A", "new").unwrap();
        let before = backups.config.get();
        // For example a drive that is not connected.
        folder.close().unwrap();
        assert_eq!(backups.run(day(2)).unwrap_err().code, "AUTO_BACKUP_FOLDER_MISSING");
        assert_eq!(backups.config.get(), before);
    }

    #[test]
    fn names_with_a_path_are_never_deleted() {
        let config = Config::read(json!({"folder": "x", "files": ["a.rambak", "../b", "/c", "d/e", 3]})).unwrap();
        assert_eq!(config.files, ["a.rambak"]);
    }
}
