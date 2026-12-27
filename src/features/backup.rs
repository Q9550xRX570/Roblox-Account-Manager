//! Saves the accounts to a file with a password and reads such files.

use std::fs;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use crate::accounts::AccountStore;
use crate::accounts::encryption::{DecryptError, PasswordKey, new_salt_base64};
use crate::core::{Failure, Outcome, atomic, json};

const FORMAT: &str = "ram-accounts-backup";
const VERSION: i64 = 1;
const SHORTEST_PASSWORD: usize = 8;

type Accounts = Map<String, Value>;

/// Returns the number of saved accounts.
pub fn export(store: &AccountStore, path: &Path, password: &str) -> Outcome<usize> {
    if password.chars().count() < SHORTEST_PASSWORD {
        let text = format!("Use a password with at least {SHORTEST_PASSWORD} characters.");
        return Err(Failure::new("BACKUP_PASSWORD_TOO_SHORT", "Backup Password Too Short", text));
    }
    let accounts = store.records();
    if accounts.is_empty() {
        let text = "There are no saved accounts to export.";
        return Err(Failure::new("BACKUP_NO_ACCOUNTS", "Nothing To Export", text));
    }
    let count = accounts.len();
    let salt = new_salt_base64();
    let key = PasswordKey::new(password, &salt).map_err(|error| Failure::unexpected("Exporting accounts", error))?;
    let time = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    let data = key.seal(&json!({"accounts": accounts, "exported_at": time}));
    let document = json!({"format": FORMAT, "version": VERSION, "salt": salt, "data": data});
    atomic::write_json(path, &document, ".backup.", true).map_err(|error| {
        let text = "The backup file could not be written. Check the location and try again.";
        Failure::new("BACKUP_WRITE_FAILED", "Backup Could Not Be Saved", text).detail(error)
    })?;
    Ok(count)
}

fn damaged(detail: impl std::fmt::Display) -> Failure {
    let text = "The backup file is damaged and could not be decoded.";
    Failure::new("BACKUP_MALFORMED", "Backup Is Damaged", text).detail(detail)
}

/// Returns the accounts with a cookie and how many have none.
fn read(path: &Path, password: &str) -> Outcome<(Accounts, usize)> {
    let document: Value = fs::read(path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|error| error.to_string()))
        .map_err(|error| {
            let text = "The file could not be opened as a backup.";
            Failure::new("BACKUP_UNREADABLE", "Backup Could Not Be Read", text).detail(error)
        })?;
    let (salt, data) = match (document["salt"].as_str(), &document["data"]) {
        (Some(salt), data @ Value::Object(_)) if document["format"] == FORMAT => (salt, data),
        _ => {
            let text = "This file is not an account backup made by this application.";
            return Err(Failure::new("BACKUP_FORMAT_INVALID", "Not A Backup File", text));
        }
    };
    if json::integer(&document["version"]) != Some(VERSION) {
        let text = "This backup was made by a different version of the application.";
        let failure = Failure::new("BACKUP_VERSION_UNSUPPORTED", "Backup Version Not Supported", text);
        return Err(failure.detail(format!("Backup version: {}", document["version"])));
    }
    let salt = BASE64.decode(salt).map_err(damaged)?;
    let content = PasswordKey::from_salt_bytes(password, &salt).open(data).map_err(|error| match error {
        DecryptError::Password => {
            let text = "The password did not unlock this backup.";
            Failure::new("BACKUP_PASSWORD_INVALID", "Wrong Backup Password", text)
        }
        other => damaged(format!("{other:?}")),
    })?;
    let Some(accounts) = content["accounts"].as_object() else {
        let text = "The backup does not contain an account list.";
        return Err(Failure::new("BACKUP_MALFORMED", "Backup Is Damaged", text));
    };
    let has_cookie = |record: &Value| record["cookie"].as_str().is_some_and(|cookie| !cookie.trim().is_empty());
    let usable: Accounts =
        accounts.iter().filter(|(_, record)| has_cookie(record)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let without = accounts.len() - usable.len();
    Ok((usable, without))
}

/// Adds the accounts of a backup. Returns what happened as a text for the user.
pub fn import(store: &AccountStore, path: &Path, password: &str, replace: bool) -> Outcome<String> {
    let (imported, mut skipped) = read(path, password)?;
    if imported.is_empty() {
        let text = "The backup does not contain any usable accounts.";
        return Err(Failure::new("BACKUP_NO_ACCOUNTS", "Nothing To Import", text));
    }
    let (mut added, mut updated) = (0, 0);
    let change = |accounts: &mut Accounts| {
        for (name, mut record) in imported {
            let Some(old) = accounts.get(&name) else {
                accounts.insert(name, record);
                added += 1;
                continue;
            };
            if !replace {
                skipped += 1;
                continue;
            }
            let known = old.get("cookie_valid").or(old.get("valid"));
            if known == Some(&Value::Bool(false)) && old["cookie"] == record["cookie"] {
                record["cookie_valid"] = false.into();
            }
            accounts.insert(name, record);
            updated += 1;
        }
    };
    store.change(change).map_err(|error| Failure::unexpected("Saving imported accounts", error))?;
    Ok(format!("Added {added}, updated {updated}, skipped {skipped}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::store::testing::store;

    #[test]
    fn a_backup_restores_accounts() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        let file = folder.path().join("a.rambak");
        assert_eq!(export(&store, &file, "short").unwrap_err().code, "BACKUP_PASSWORD_TOO_SHORT");
        assert_eq!(export(&store, &file, "long enough").unwrap(), 3);
        store.delete("A").unwrap();
        store.set_note("B", "new").unwrap();

        assert_eq!(import(&store, &file, "wrong one", false).unwrap_err().code, "BACKUP_PASSWORD_INVALID");
        assert_eq!(import(&store, &file, "long enough", false).unwrap(), "Added 1, updated 0, skipped 2.");
        assert_eq!(store.get("B").unwrap().note, "new");
        assert_eq!(import(&store, &file, "long enough", true).unwrap(), "Added 0, updated 3, skipped 0.");
        assert_eq!(store.get("B").unwrap().note, "");
    }

    #[test]
    fn other_files_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        let file = folder.path().join("a.rambak");
        for (content, code) in [
            ("no", "BACKUP_UNREADABLE"),
            ("[]", "BACKUP_FORMAT_INVALID"),
            (r#"{"format":"ram-accounts-backup","version":2,"salt":"","data":{}}"#, "BACKUP_VERSION_UNSUPPORTED"),
            (r#"{"format":"ram-accounts-backup","version":1,"salt":"!","data":{}}"#, "BACKUP_MALFORMED"),
            (r#"{"format":"ram-accounts-backup","version":1,"salt":"","data":{}}"#, "BACKUP_MALFORMED"),
        ] {
            fs::write(&file, content).unwrap();
            assert_eq!(import(&store, &file, "long enough", false).unwrap_err().code, code, "{content}");
        }
    }
}
