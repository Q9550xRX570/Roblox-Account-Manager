//! `saved_accounts.json`: loading, saving, backup and recovery.

use std::collections::VecDeque;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde_json::{Map, Value, json};

use super::encryption::{DecryptError, EncryptionConfig, Encryptor, HardwareKey, Method, PasswordKey};
use crate::core::atomic;
use crate::core::json as text;
use crate::core::{Failure, Outcome};
use crate::say;

pub type Record = Map<String, Value>;

/// A copy of what is known about an account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    pub username: String,
    pub cookie: String,
    /// Empty when it is not known.
    pub user_id: String,
    pub password: String,
    pub note: String,
    pub avatar_url: String,
    /// `None` until the cookie was checked.
    pub cookie_valid: Option<bool>,
    pub roblox_plus: Option<bool>,
    pub roblox_premium: Option<bool>,
}

impl Account {
    fn from_record(username: &str, record: &Record) -> Self {
        let field = |key: &str| text::text(record, key).to_owned();
        Self {
            username: username.to_owned(),
            cookie: field("cookie"),
            user_id: user_id(record).unwrap_or_default(),
            password: field("password"),
            note: field("note"),
            avatar_url: field("avatar_url"),
            cookie_valid: record.get("cookie_valid").and_then(Value::as_bool),
            roblox_plus: record.get("roblox_plus").and_then(Value::as_bool),
            roblox_premium: record.get("roblox_premium").and_then(Value::as_bool),
        }
    }
}

/// The user ID as digits, stored as a number or as text.
pub fn user_id(record: &Record) -> Option<String> {
    let id = match record.get("user_id")? {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.trim().to_owned(),
        _ => return None,
    };
    (id.bytes().all(|byte| byte.is_ascii_digit()) && id.bytes().any(|byte| byte != b'0')).then_some(id)
}

/// Why the saved accounts could not be opened at the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupError {
    PasswordRequired,
    WrongPassword(String),
    /// Encrypted on another computer.
    Hardware(String),
    Damaged(String),
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PasswordRequired => f.write_str("Password is required for password-based encryption."),
            Self::WrongPassword(text) | Self::Hardware(text) | Self::Damaged(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for StartupError {}

struct State {
    accounts: Map<String, Value>,
    secure: Map<String, Value>,
    /// Secure settings of a kind this version cannot open. They are kept as they are.
    locked_secure: Option<Map<String, Value>>,
    encryptor: Option<Encryptor>,
    /// The accounts came from the backup, do not overwrite it with the damaged file.
    using_backup: bool,
    launches: VecDeque<(String, Launch)>,
}

/// A launch of this session, used to match Roblox windows to accounts.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub user_id: String,
    /// Seconds since 1970.
    pub time: f64,
}

/// The saved accounts. Every method can be called from any thread.
pub struct AccountStore {
    file: PathBuf,
    backup: PathBuf,
    pub config: EncryptionConfig,
    state: Mutex<State>,
    version: AtomicU64,
}

struct Payload {
    accounts: Map<String, Value>,
    secure: Option<Value>,
    bytes: Vec<u8>,
    encrypted: bool,
}

impl AccountStore {
    pub fn open(data_dir: &Path, password: Option<&str>) -> Result<Self, StartupError> {
        let _ = fs::create_dir_all(data_dir);
        let file = data_dir.join("saved_accounts.json");
        let backup = data_dir.join("saved_accounts.json.bak");
        let config = EncryptionConfig::load(data_dir);
        let encryptor = match config.method() {
            Method::None => None,
            Method::Hardware => Some(Encryptor::Hardware(HardwareKey::new())),
            Method::Password => {
                let password = password.ok_or(StartupError::PasswordRequired)?;
                let salt = config.salt().ok_or_else(|| {
                    StartupError::Damaged("Password encryption is enabled, but its salt is missing.".into())
                })?;
                Some(Encryptor::Password(PasswordKey::new(password, &salt).map_err(|_| {
                    StartupError::Damaged("The password encryption configuration is invalid.".into())
                })?))
            }
        };
        let store = Self {
            file,
            backup,
            config,
            state: Mutex::new(State {
                accounts: Map::new(),
                secure: Map::new(),
                locked_secure: None,
                encryptor,
                using_backup: false,
                launches: VecDeque::new(),
            }),
            version: AtomicU64::new(0),
        };
        store.load()?;
        Ok(store)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn load(&self) -> Result<(), StartupError> {
        if !self.file.exists() && !self.backup.exists() {
            return Ok(());
        }
        let mut state = self.state();
        let payload = match read(&self.file, state.encryptor.as_ref(), false) {
            Ok(payload) => payload,
            Err(error) => {
                let Ok(payload) = read(&self.backup, state.encryptor.as_ref(), true) else {
                    return Err(error);
                };
                state.using_backup = true;
                say!(
                    "[WARNING] Accounts recovered from saved_accounts.json.bak. Recent changes may be missing."
                );
                payload
            }
        };
        // The computer was turned off while the encryption was changed. This file does not say whether the password is
        // right, but the other one does. A wrong one would be the new one from the next save on.
        if state.encryptor.is_some()
            && !payload.encrypted
            && let Err(error @ StartupError::WrongPassword(_)) = read(&self.backup, state.encryptor.as_ref(), true)
        {
            return Err(error);
        }
        state.accounts = payload.accounts;
        for record in state.accounts.values_mut().filter_map(Value::as_object_mut) {
            if !record.contains_key("note") {
                record.insert("note".into(), "".into());
            }
            if !record.contains_key("cookie_valid") {
                let old = record.get("valid").filter(|value| value.is_boolean()).cloned();
                record.insert("cookie_valid".into(), old.unwrap_or(Value::Null));
            }
        }
        let (secure, locked) = open_secure(payload.secure);
        state.secure = secure;
        state.locked_secure = locked;
        Ok(())
    }

    /// Backup file the accounts were recovered from, until they are saved again.
    pub fn recovered_from(&self) -> Option<&Path> {
        self.state().using_backup.then_some(self.backup.as_path())
    }

    fn save(&self, state: &mut State) -> io::Result<()> {
        let contents = contents(state, state.encryptor.as_ref());
        let mut backup = Some(contents.clone());
        if state.using_backup {
            backup = None;
        } else if self.file.exists() {
            match read(&self.file, state.encryptor.as_ref(), false) {
                Ok(previous) if previous.encrypted == state.encryptor.is_some() => {
                    backup = Some(previous.bytes);
                }
                Ok(_) => {}
                // The main file was damaged from outside, keep a good backup.
                Err(_) => {
                    if read(&self.backup, state.encryptor.as_ref(), true).is_ok() {
                        backup = None;
                    }
                }
            }
        }
        if let Some(backup) = backup {
            write(&self.backup, &backup)?;
        }
        write(&self.file, &contents)?;
        state.using_backup = false;
        Ok(())
    }

    /// Grows with every change, so views know when to update.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn changed(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    /// Changes the accounts and saves them. A failed save undoes the change.
    pub fn change<T>(&self, change: impl FnOnce(&mut Map<String, Value>) -> T) -> io::Result<T> {
        let mut state = self.state();
        let before = state.accounts.clone();
        let result = change(&mut state.accounts);
        if state.accounts == before {
            return Ok(result);
        }
        if let Err(error) = self.save(&mut state) {
            state.accounts = before;
            return Err(error);
        }
        self.changed();
        Ok(result)
    }

    /// Changes the accounts without writing the file. Used by checks that touch many
    /// accounts and call [`Self::save_now`] at the end.
    pub fn change_unsaved<T>(&self, change: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
        let result = change(&mut self.state().accounts);
        self.changed();
        result
    }

    pub fn save_now(&self) -> io::Result<()> {
        let mut state = self.state();
        self.save(&mut state)
    }

    pub fn accounts(&self) -> Vec<Account> {
        self.state()
            .accounts
            .iter()
            .filter_map(|(name, record)| Some(Account::from_record(name, record.as_object()?)))
            .collect()
    }

    pub fn records(&self) -> Map<String, Value> {
        self.state().accounts.clone()
    }

    pub fn names(&self) -> Vec<String> {
        self.state().accounts.keys().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.state().accounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn contains(&self, username: &str) -> bool {
        self.state().accounts.contains_key(username)
    }

    pub fn get(&self, username: &str) -> Option<Account> {
        let state = self.state();
        Some(Account::from_record(username, state.accounts.get(username)?.as_object()?))
    }

    /// Adds an account or replaces it after a new login. A cookie comes without a password, so an existing
    /// one is kept like the note.
    pub fn insert(&self, username: &str, mut record: Record, save: bool) -> io::Result<()> {
        let merge = |accounts: &mut Map<String, Value>| {
            for key in ["note", "password"] {
                if text::text(&record, key).is_empty()
                    && let Some(old) = accounts.get(username).and_then(|old| old.get(key))
                {
                    record.insert(key.into(), old.clone());
                }
            }
            accounts.insert(username.to_owned(), Value::Object(record));
        };
        if save {
            self.change(merge)
        } else {
            self.change_unsaved(merge);
            Ok(())
        }
    }

    /// Roblox has given an account a new cookie and will refuse the old one some time later.
    pub fn renew_cookie(&self, old: &str, new: &str) -> io::Result<()> {
        let names = self.change(|accounts| {
            let mut names = Vec::new();
            for (name, record) in accounts.iter_mut() {
                if let Some(record) = record.as_object_mut().filter(|record| text::text(record, "cookie") == old) {
                    record.insert("cookie".into(), new.into());
                    // Only who is signed in gets one.
                    record.insert("cookie_valid".into(), true.into());
                    record.shift_remove("valid");
                    names.push(name.clone());
                }
            }
            names
        })?;
        for name in names {
            say!("[INFO] Roblox has renewed the cookie of {name}, the new one is saved.");
        }
        Ok(())
    }

    pub fn delete(&self, username: &str) -> io::Result<bool> {
        Ok(self.delete_all(&[username.to_owned()])?.is_empty())
    }

    /// Deletes accounts together, so the backup still has all of them. Returns the names that were not found.
    pub fn delete_all(&self, usernames: &[String]) -> io::Result<Vec<String>> {
        let missing = self.change(|accounts| {
            let names = usernames.iter().filter(|name| accounts.shift_remove(name.as_str()).is_none());
            names.cloned().collect::<Vec<_>>()
        })?;
        tell_each(usernames, &missing, "Deleted account");
        Ok(missing)
    }

    /// Sorts the accounts. Names that are missing in `order` stay at the end.
    pub fn reorder(&self, order: &[String]) -> io::Result<()> {
        // Two maps with a different order are equal, so `change` would not notice it.
        let mut state = self.state();
        let before = state.accounts.clone();
        let mut sorted = Map::new();
        for name in order {
            if let Some(record) = state.accounts.shift_remove(name) {
                sorted.insert(name.clone(), record);
            }
        }
        sorted.append(&mut state.accounts);
        state.accounts = sorted;
        if let Err(error) = self.save(&mut state) {
            state.accounts = before;
            return Err(error);
        }
        self.changed();
        Ok(())
    }

    pub fn set_note(&self, username: &str, note: &str) -> io::Result<bool> {
        Ok(self.set_notes(&[username.to_owned()], note)?.is_empty())
    }

    /// Gives several accounts the same note. Returns the names that were not found.
    pub fn set_notes(&self, usernames: &[String], note: &str) -> io::Result<Vec<String>> {
        let missing = self.change(|accounts| {
            let mut missing = Vec::new();
            for name in usernames {
                match accounts.get_mut(name).and_then(Value::as_object_mut) {
                    Some(record) => _ = record.insert("note".into(), note.into()),
                    None => missing.push(name.clone()),
                }
            }
            missing
        })?;
        tell_each(usernames, &missing, "Note updated for account");
        Ok(missing)
    }

    /// Notes that a launch worked, so the cookie is fine, and which account started it.
    pub fn record_launch(&self, username: &str, cookie: &str, tracker: &str, time: f64) -> String {
        let mut state = self.state();
        let Some(record) = state.accounts.get_mut(username).and_then(Value::as_object_mut) else {
            return String::new();
        };
        let id = user_id(record).unwrap_or_default();
        let same_cookie = text::text(record, "cookie") == cookie;
        let known = record.get("cookie_valid") == Some(&Value::Bool(true)) && !record.contains_key("valid");
        if same_cookie && !known {
            record.insert("cookie_valid".into(), true.into());
            record.shift_remove("valid");
            self.changed();
            if let Err(error) = self.save(&mut state) {
                say!("[WARNING] The account status could not be saved: {error}");
            }
        }
        if !tracker.is_empty() && !id.is_empty() {
            state.launches.retain(|(known, _)| known != tracker);
            state.launches.push_back((tracker.to_owned(), Launch { user_id: id.clone(), time }));
            while state.launches.len() > 256 {
                state.launches.pop_front();
            }
        }
        id
    }

    /// Launches of this session by browser tracker ID, oldest first.
    pub fn launches(&self) -> Vec<(String, Launch)> {
        self.state().launches.iter().cloned().collect()
    }

    pub fn secure_setting(&self, key: &str) -> Option<Value> {
        self.state().secure.get(key).cloned()
    }

    /// Stores a sensitive setting next to the accounts. `None` removes it.
    pub fn set_secure_setting(&self, key: &str, value: Option<Value>) -> Outcome {
        let title = if value.is_some() {
            "Secure Setting Could Not Be Saved"
        } else {
            "Secure Setting Could Not Be Removed"
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(Failure::new(
                "SECURE_SETTING_KEY_INVALID",
                title,
                "The secure setting name is invalid.",
            ));
        }
        let mut state = self.state();
        if state.locked_secure.is_some() {
            return Err(Failure::new(
                "SECURE_SETTINGS_UNAVAILABLE",
                title,
                "Encrypted secure settings could not be opened on this computer.",
            )
            .detail("The existing encrypted secure settings were preserved."));
        }
        let before = state.secure.clone();
        match value {
            Some(value) => {
                state.secure.insert(key.to_owned(), value);
            }
            None => {
                state.secure.shift_remove(key);
            }
        }
        self.save(&mut state).map_err(|error| {
            state.secure = before;
            say!("[ERROR] Failed to save secure setting '{key}': {error}");
            Failure::unexpected(&format!("Saving secure setting '{key}'"), error)
        })
    }

    pub fn encryption_method(&self) -> Method {
        self.config.method()
    }

    /// Encrypts everything in a different way. On a problem nothing changes.
    pub fn switch_encryption(&self, method: Method, password: Option<&str>) -> Result<(), String> {
        // Before the first choice nothing is encrypted either, but the choice has to be remembered.
        let is_done = || method == self.config.method() && self.config.is_setup_complete();
        if is_done() {
            say!("[INFO] Already using this encryption method");
            return Ok(());
        }
        let salt = (method == Method::Password).then(super::encryption::new_salt);
        let encryptor = match method {
            Method::None => None,
            Method::Hardware => Some(Encryptor::Hardware(HardwareKey::new())),
            Method::Password => {
                let password = password.ok_or("Password must be provided for password encryption")?;
                let salt = salt.as_deref().unwrap_or_default();
                Some(Encryptor::Password(PasswordKey::new(password, salt)?))
            }
        };

        // Making a key can take seconds, the accounts can be used until here.
        let mut state = self.state();
        if is_done() {
            return Ok(());
        }
        // The computer can turn off at any moment, and the settings have the only salt. So the accounts are saved in
        // the old way first, and then in an order in which one of the two files always fits the settings.
        let failed = |error: io::Error| error.to_string();
        self.save(&mut state).map_err(failed)?;
        let old_backup = fs::read(&self.backup).map_err(failed)?;
        let old_config = self.config.snapshot();
        let contents = contents(&state, encryptor.as_ref());
        write(&self.backup, &contents).map_err(failed)?;
        let saved = self.config.set(method, salt.as_deref()).and_then(|()| write(&self.file, &contents));
        if let Err(error) = saved {
            if self.config.replace(old_config).is_ok() {
                if let Err(error) = write(&self.backup, &old_backup) {
                    say!("[ERROR] Could not restore the previous account backup: {error}");
                }
                return Err(error.to_string());
            }
            // Without a way back the new settings stay. The next save writes the file that is missing.
            say!("[WARNING] saved_accounts.json could not be written, only its backup: {error}");
            state.using_backup = true;
        }
        state.encryptor = encryptor;
        say!("[SUCCESS] Switched to {} encryption", method.name());
        Ok(())
    }
}

fn tell_each(names: &[String], missing: &[String], done: &str) {
    for name in names {
        if missing.contains(name) {
            say!("[ERROR] Account '{name}' not found");
        } else {
            say!("[SUCCESS] {done}: {name}");
        }
    }
}

/// The accounts like they are in the file.
fn contents(state: &State, encryptor: Option<&Encryptor>) -> Vec<u8> {
    let payload = json!({
        "accounts": state.accounts,
        "secure_settings": state.locked_secure.as_ref().unwrap_or(&state.secure),
    });
    let document = match encryptor {
        Some(encryptor) => json!({"encrypted": true, "data": encryptor.seal(&payload)}),
        None => payload,
    };
    text::pretty(&document).into_bytes()
}

/// Writes next to the file first, so the accounts are never cut off half way.
fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let written = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        atomic::replace(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn read(path: &Path, encryptor: Option<&Encryptor>, backup: bool) -> Result<Payload, StartupError> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let damaged = |message: String| StartupError::Damaged(message);
    let bytes = atomic::read(path).ok().flatten();
    let bytes = bytes.ok_or_else(|| damaged(format!("{name} could not be read.")))?;
    let document: Value = serde_json::from_slice(&bytes)
        .map_err(|_| damaged(format!("{name} does not contain valid JSON.")))?;
    let Value::Object(mut document) = document else {
        return Err(damaged(format!("{name} does not contain an account object.")));
    };
    let encrypted = document.get("encrypted").is_some_and(text::truthy);
    if backup && encrypted != encryptor.is_some() {
        return Err(damaged("The account backup does not match the active encryption method.".into()));
    }
    let mut data = if encrypted {
        let encryptor = encryptor.ok_or_else(|| {
            damaged("The account file is encrypted, but encryption is disabled in its configuration.".into())
        })?;
        let opened = encryptor.open(document.get("data").unwrap_or(&Value::Null));
        match opened {
            Ok(Value::Object(data)) => data,
            Ok(_) => return Err(damaged("The decrypted account payload is not an object.".into())),
            Err(DecryptError::Password) => {
                return Err(StartupError::WrongPassword(format!(
                    "The password did not authenticate {name}."
                )));
            }
            Err(DecryptError::Hardware) => {
                return Err(StartupError::Hardware(
                    "The hardware-encrypted account file could not be opened with a compatible key.".into(),
                ));
            }
            Err(DecryptError::Malformed(_)) => {
                return Err(damaged(format!("{name} contains a malformed encrypted payload.")));
            }
        }
    } else {
        std::mem::take(&mut document)
    };
    let secure = data.get("secure_settings").cloned();
    // Very old files only contain the accounts.
    let (accounts, secure) = match data.shift_remove("accounts") {
        Some(Value::Object(accounts)) => (accounts, secure),
        Some(_) => return Err(damaged(format!("{name} contains invalid account records."))),
        None => (data, None),
    };
    if accounts.values().any(|record| !record.is_object()) {
        return Err(damaged(format!("{name} contains invalid account records.")));
    }
    Ok(Payload { accounts, secure, bytes, encrypted })
}

/// Returns the readable settings, or the unreadable ones to keep.
fn open_secure(secure: Option<Value>) -> (Map<String, Value>, Option<Map<String, Value>>) {
    let Some(Value::Object(secure)) = secure else { return (Map::new(), None) };
    if !secure.get("encrypted").is_some_and(text::truthy) {
        return (secure, None);
    }
    let supported = secure.get("method").and_then(Value::as_str) == Some("hardware")
        && secure.get("version").and_then(Value::as_i64) == Some(1)
        && secure.get("data").is_some_and(Value::is_object);
    if !supported {
        say!("[ERROR] Secure settings use an unsupported encrypted format");
        return (Map::new(), Some(secure));
    }
    match Encryptor::Hardware(HardwareKey::new()).open(&secure["data"]) {
        Ok(Value::Object(settings)) => (settings, None),
        Ok(_) => {
            say!("[ERROR] Decrypted secure settings are not valid");
            (Map::new(), Some(secure))
        }
        Err(_) => {
            say!("[ERROR] Failed to decrypt secure settings");
            (Map::new(), Some(secure))
        }
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// Accounts `A`, `B` and `C` with the user IDs 11, 22 and 33.
    pub fn store(folder: &Path) -> std::sync::Arc<AccountStore> {
        let store = AccountStore::open(folder, None).unwrap();
        for (name, id) in [("A", 11), ("B", 22), ("C", 33)] {
            let record = serde_json::json!({"cookie": name, "user_id": id});
            store.insert(name, record.as_object().unwrap().clone(), false).unwrap();
        }
        store.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(cookie: &str) -> Record {
        json!({"username": "x", "cookie": cookie, "user_id": 5, "note": ""}).as_object().unwrap().clone()
    }

    fn open(folder: &Path) -> AccountStore {
        AccountStore::open(folder, None).unwrap()
    }

    #[test]
    fn the_first_choice_can_be_no_encryption() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        assert!(!store.config.is_setup_complete());
        store.switch_encryption(Method::None, None).unwrap();
        assert!(store.config.is_setup_complete() && open(folder.path()).config.is_setup_complete());
    }

    #[test]
    fn accounts_keep_their_order_and_unknown_fields() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("saved_accounts.json"),
            r#"{"Zed": {"cookie": "a", "custom": [1], "valid": false}, "Abe": {"cookie": "b", "user_id": "77"}}"#,
        )
        .unwrap();
        let store = open(folder.path());
        assert_eq!(store.names(), ["Zed", "Abe"]);
        assert_eq!(store.get("Zed").unwrap().cookie_valid, Some(false));
        assert_eq!(store.get("Abe").unwrap().user_id, "77");
        assert!(store.set_note("Abe", "günlük").unwrap());

        let store = open(folder.path());
        assert_eq!(store.names(), ["Zed", "Abe"]);
        assert_eq!(store.records()["Zed"]["custom"], json!([1]));
        assert_eq!(store.get("Abe").unwrap().note, "günlük");
    }

    #[test]
    fn a_new_login_keeps_the_note_and_the_password() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        store.insert("A", record("1"), true).unwrap();
        store.set_note("A", "main").unwrap();
        let with_password = |cookie: &str, password: &str| {
            let mut record = record(cookie);
            record.insert("password".into(), password.into());
            store.insert("A", record, true).unwrap();
            let account = store.get("A").unwrap();
            assert_eq!((account.cookie.as_str(), account.note.as_str()), (cookie, "main"));
            account.password
        };
        assert_eq!(with_password("2", "first"), "first");
        assert_eq!(with_password("3", ""), "first");
        assert_eq!(with_password("4", "second"), "second");
    }

    #[test]
    fn a_renewed_cookie_replaces_only_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        for (name, cookie) in [("A", "one"), ("B", "two")] {
            store.insert(name, record(cookie), true).unwrap();
        }
        store.set_note("A", "main").unwrap();
        store.renew_cookie("one", "new").unwrap();
        // The answer to an older request can come later.
        store.renew_cookie("one", "another").unwrap();
        let store = open(folder.path());
        let account = store.get("A").unwrap();
        assert_eq!((account.cookie.as_str(), account.note.as_str(), account.cookie_valid), ("new", "main", Some(true)));
        assert_eq!(store.get("B").unwrap().cookie, "two");
    }

    #[test]
    fn several_accounts_are_changed_with_one_save() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        for name in ["A", "B", "C"] {
            store.insert(name, record(name), true).unwrap();
        }
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        // A save is the backup and the file.
        atomic::testing::refuse(2..u32::MAX);
        assert_eq!(store.set_notes(&names(&["A", "gone", "B"]), "main").unwrap(), ["gone"]);
        assert_eq!(store.get("B").unwrap().note, "main");
        atomic::testing::refuse(2..u32::MAX);
        assert!(store.delete_all(&names(&["A", "B"])).unwrap().is_empty());
        atomic::testing::refuse(0..0);
        assert_eq!(open(folder.path()).names(), ["C"]);
        fs::write(folder.path().join("saved_accounts.json"), "damaged").unwrap();
        assert_eq!(open(folder.path()).names(), ["A", "B", "C"], "the backup has the accounts that were deleted");
    }

    #[test]
    fn damaged_file_is_recovered_from_the_backup() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        store.insert("A", record("1"), true).unwrap();
        store.insert("B", record("2"), true).unwrap();
        let file = folder.path().join("saved_accounts.json");
        fs::write(&file, "{\"accounts\": {").unwrap();

        let store = open(folder.path());
        assert_eq!(store.names(), ["A"], "the backup is one step behind");
        assert!(store.recovered_from().is_some());
        store.insert("C", record("3"), true).unwrap();
        assert!(store.recovered_from().is_none());
        assert_eq!(open(folder.path()).names(), ["A", "C"]);
    }

    #[test]
    fn damaged_file_without_backup_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("saved_accounts.json"), "oops").unwrap();
        let error = AccountStore::open(folder.path(), None).err().unwrap();
        assert_eq!(error, StartupError::Damaged("saved_accounts.json does not contain valid JSON.".into()));
    }

    #[test]
    fn switching_encryption_and_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        store.insert("Ayşe", record("1"), true).unwrap();
        store.set_secure_setting("ws", Some(json!("secret"))).unwrap();
        store.switch_encryption(Method::Password, Some("p")).unwrap();
        for name in ["saved_accounts.json", "saved_accounts.json.bak"] {
            let text = fs::read_to_string(folder.path().join(name)).unwrap();
            assert!(!text.contains("Ayşe") && text.contains("ciphertext"), "{name}");
        }
        assert_eq!(AccountStore::open(folder.path(), None).err(), Some(StartupError::PasswordRequired));
        assert!(matches!(
            AccountStore::open(folder.path(), Some("q")).err(),
            Some(StartupError::WrongPassword(_))
        ));
        let store = AccountStore::open(folder.path(), Some("p")).unwrap();
        assert_eq!(store.secure_setting("ws"), Some(json!("secret")));
        store.switch_encryption(Method::Hardware, None).unwrap();
        let store = open(folder.path());
        assert_eq!(store.names(), ["Ayşe"]);
        store.switch_encryption(Method::None, None).unwrap();
        assert_eq!(open(folder.path()).get("Ayşe").unwrap().cookie, "1");
    }

    #[test]
    fn a_wrong_password_is_noticed_after_an_interrupted_switch() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        store.insert("A", record("1"), true).unwrap();
        let file = folder.path().join("saved_accounts.json");
        let before = fs::read(&file).unwrap();
        store.switch_encryption(Method::Password, Some("p")).unwrap();
        // Everything was written except for this file.
        fs::write(&file, before).unwrap();
        let wrong = AccountStore::open(folder.path(), Some("q")).err();
        assert!(matches!(wrong, Some(StartupError::WrongPassword(_))), "{wrong:?}");
        assert_eq!(AccountStore::open(folder.path(), Some("p")).unwrap().names(), ["A"]);
        // Without the other file nobody can tell, and the accounts are still there.
        fs::remove_file(folder.path().join("saved_accounts.json.bak")).unwrap();
        assert_eq!(AccountStore::open(folder.path(), Some("p")).unwrap().names(), ["A"]);
    }

    #[test]
    fn failed_switch_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        store.insert("A", record("1"), true).unwrap();
        // The temporary file cannot be created, so saving fails.
        fs::create_dir(folder.path().join("saved_accounts.json.tmp")).unwrap();
        assert!(store.switch_encryption(Method::Password, Some("p")).is_err());
        assert_eq!(store.encryption_method(), Method::None);
        fs::remove_dir(folder.path().join("saved_accounts.json.tmp")).unwrap();
        assert_eq!(open(folder.path()).names(), ["A"]);
        store.insert("B", record("2"), true).unwrap();
        assert_eq!(open(folder.path()).names(), ["A", "B"]);
    }

    #[test]
    fn a_problem_while_switching_loses_nothing() {
        let ways = [Method::None, Method::Hardware, Method::Password];
        let pairs = ways.iter().flat_map(|old| ways.iter().map(move |new| (*old, *new)));
        // Without power nothing is written any more, and a virus scanner can keep a single file open.
        let problems = (0..=5).flat_map(|first| [first..u32::MAX, first..first + 1]);
        let cases =
            pairs.filter(|(old, new)| old != new).flat_map(|pair| problems.clone().map(move |files| (pair, files)));
        for ((old, new), files) in cases {
            let case = format!("{old:?} to {new:?} without the files {files:?}");
            let folder = tempfile::tempdir().unwrap();
            // Only one of the two ways needs the password.
            let next_start = || {
                let store = AccountStore::open(folder.path(), Some("p"));
                store.unwrap_or_else(|error| panic!("{case}: {error}"))
            };
            let store = open(folder.path());
            store.insert("A", record("1"), true).unwrap();
            store.switch_encryption(old, Some("p")).unwrap();
            store.insert("B", record("2"), true).unwrap();

            atomic::testing::refuse(files.clone());
            let switched = store.switch_encryption(new, Some("p")).is_ok();
            atomic::testing::refuse(0..0);
            assert_eq!(next_start().names(), ["A", "B"], "{case}");

            // With the settings and the backup written it goes on, when there is no way back.
            assert_eq!(switched, files.start == 5 || files == (4..u32::MAX), "{case}");
            let method = if switched { new } else { old };
            assert_eq!(store.encryption_method(), method, "{case}");
            store.insert("C", record("3"), true).unwrap();
            let store = next_start();
            assert_eq!((store.names().len(), store.encryption_method()), (3, method), "{case}");
            assert!(store.recovered_from().is_none(), "{case}");
        }
    }

    #[test]
    fn unreadable_secure_settings_survive() {
        let folder = tempfile::tempdir().unwrap();
        let secure = json!({"encrypted": true, "method": "future", "version": 9});
        fs::write(
            folder.path().join("saved_accounts.json"),
            json!({"accounts": {"A": {"cookie": "x"}}, "secure_settings": secure}).to_string(),
        )
        .unwrap();
        let store = open(folder.path());
        assert_eq!(
            store.set_secure_setting("a", Some(json!(1))).unwrap_err().code,
            "SECURE_SETTINGS_UNAVAILABLE"
        );
        store.set_note("A", "n").unwrap();
        let text = fs::read_to_string(folder.path().join("saved_accounts.json")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["secure_settings"], secure);
    }

    #[test]
    fn launches_are_limited_and_mark_the_cookie() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(folder.path());
        store.insert("A", record("c"), true).unwrap();
        assert_eq!(store.record_launch("A", "other", "0", 1.0), "5");
        assert_eq!(store.get("A").unwrap().cookie_valid, None, "the cookie was replaced meanwhile");
        for n in 1..=300 {
            store.record_launch("A", "c", &n.to_string(), f64::from(n));
        }
        assert_eq!(store.get("A").unwrap().cookie_valid, Some(true));
        let launches = store.launches();
        assert_eq!((launches.len(), launches[0].0.as_str()), (256, "45"));
    }
}
