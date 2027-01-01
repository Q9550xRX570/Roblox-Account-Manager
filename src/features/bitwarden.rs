//! Reads and saves Roblox passwords in Bitwarden, with its own command line program `bw`.
//!
//! The master password is never saved. It and all passwords are handed over in ways other users of the computer cannot
//! see: not as arguments, only in the environment or the input of the program.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use crate::core::{Failure, Outcome, Settings};
use crate::platform;
use crate::say;

/// Where the user has `bw`, when it is not found alone.
pub const PROGRAM: &str = "bitwarden_cli";
const WEBSITE: &str = "https://www.roblox.com";
/// `bw` starts slowly and talks to its server.
const LONGEST: Duration = Duration::from_secs(60);
/// After this time without use the master password is needed again.
const OPEN_TIME: Duration = Duration::from_secs(15 * 60);
const PASSWORD: &str = "RAM_BITWARDEN_PASSWORD";

/// An entry with a name and a password for Roblox.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub title: String,
    pub username: String,
    pub password: String,
}

/// How many entries were changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub created: usize,
    pub changed: usize,
    pub same: usize,
}

struct Key {
    session: String,
    used: Instant,
}

pub struct Bitwarden {
    settings: Settings,
    key: Mutex<Option<Key>>,
}

struct Answer {
    success: bool,
    text: String,
    problem: String,
}

fn failed(code: &str, title: &str, text: &str) -> Failure {
    Failure::new(&format!("BITWARDEN_{code}"), title, text)
}

fn ask(
    program: &Path,
    arguments: &[&str],
    secrets: &[(&str, &str)],
    input: &str,
    limit: Duration,
) -> io::Result<Answer> {
    let mut command = Command::new(program);
    command.arg("--nointeraction").args(arguments).envs(secrets.iter().copied());
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    platform::hide_console(&mut command);
    let mut child = command.spawn()?;
    let (mut stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    fn read(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.map(|mut pipe| pipe.read_to_end(&mut bytes));
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }
    let (text, problem) = (read(stdout), read(stderr));
    if let Some(stdin) = &mut stdin {
        // Fails when the program has ended already, its answer tells why.
        let _ = stdin.write_all(input.as_bytes());
    }
    drop(stdin);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("no answer within {} s", limit.as_secs())));
        }
        thread::sleep(Duration::from_millis(20));
    };
    let join = |thread: thread::JoinHandle<String>| thread.join().unwrap_or_default();
    Ok(Answer {
        success: status.success(),
        text: join(text).trim().to_owned(),
        problem: join(problem).trim().to_owned(),
    })
}

fn login_of(item: &Value) -> Option<Login> {
    let text = |value: &Value| value.as_str().map(str::trim).unwrap_or_default().to_owned();
    let login = Login {
        title: text(&item["name"]),
        username: text(&item["login"]["username"]),
        // Spaces can belong to a password.
        password: item["login"]["password"].as_str().unwrap_or_default().to_owned(),
    };
    (!login.username.is_empty() && !login.password.is_empty()).then_some(login)
}

fn new_item(username: &str, password: &str) -> Value {
    json!({
        "organizationId": null, "collectionIds": null, "folderId": null, "type": 1,
        "name": format!("Roblox ({username})"), "notes": null, "favorite": false, "fields": [], "reprompt": 0,
        "login": {
            "uris": [{"match": null, "uri": WEBSITE}], "username": username, "password": password, "totp": null,
        },
        "secureNote": null, "card": null, "identity": null,
    })
}

impl Bitwarden {
    pub fn new(settings: Settings) -> Self {
        Self { settings, key: Mutex::default() }
    }

    fn key(&self) -> MutexGuard<'_, Option<Key>> {
        self.key.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn session(&self) -> Option<String> {
        let mut key = self.key();
        if key.as_ref().is_some_and(|key| key.used.elapsed() >= OPEN_TIME) {
            *key = None;
        }
        key.as_mut().map(|key| {
            key.used = Instant::now();
            key.session.clone()
        })
    }

    pub fn is_open(&self) -> bool {
        self.session().is_some()
    }

    /// The program the user has chosen, or the one that is installed.
    pub fn program(&self) -> Option<PathBuf> {
        let chosen = PathBuf::from(self.settings.text(PROGRAM));
        if chosen.is_absolute() && chosen.is_file() {
            return Some(chosen);
        }
        let names: &[&str] = if cfg!(windows) { &["bw.exe", "bw.cmd"] } else { &["bw"] };
        let search = std::env::var_os("PATH").unwrap_or_default();
        // winget puts its programs there, the PATH of a program that runs does not have it yet.
        let links = std::env::var_os("LOCALAPPDATA")
            .map(|folder| PathBuf::from(folder).join("Microsoft").join("WinGet").join("Links"));
        let folders = std::env::split_paths(&search).chain(links).filter(|folder| folder.is_absolute());
        folders.flat_map(|folder| names.iter().map(move |name| folder.join(name))).find(|program| program.is_file())
    }

    fn ask(&self, arguments: &[&str], secrets: &[(&str, &str)], input: &str) -> Outcome<Answer> {
        let program = self.program().ok_or_else(|| {
            let text = "The Bitwarden command line program (bw) was not found on this computer.";
            failed("NOT_FOUND", "Bitwarden Not Found", text)
        })?;
        ask(&program, arguments, secrets, input, LONGEST).map_err(|error| {
            let text = "The Bitwarden command line program did not work.";
            failed("PROGRAM_FAILED", "Bitwarden Did Not Answer", text).detail(error).retryable()
        })
    }

    /// Asks with the key of the open vault.
    fn ask_vault(&self, arguments: &[&str], input: &str) -> Outcome<Answer> {
        let locked =
            || failed("LOCKED", "Bitwarden Is Locked", "Bitwarden is locked. Try again and enter the master password.");
        let session = self.session().ok_or_else(locked)?;
        let answer = self.ask(arguments, &[("BW_SESSION", &session)], input)?;
        if !answer.success && answer.problem.to_lowercase().contains("vault is locked") {
            *self.key() = None;
            return Err(locked());
        }
        Ok(answer)
    }

    /// Opens the vault. The password is only used for this.
    pub fn unlock(&self, password: &str) -> Outcome {
        let status = self.ask(&["status"], &[], "")?;
        let status: Value = serde_json::from_str(&status.text).unwrap_or_default();
        if status["status"] == "unauthenticated" {
            let text = "Bitwarden is not signed in on this computer. Open a command prompt, enter \"bw login\" and try \
                        again. This is only needed once.";
            return Err(failed("SIGNED_OUT", "Sign In To Bitwarden First", text));
        }
        let answer = self.ask(&["unlock", "--raw", "--passwordenv", PASSWORD], &[(PASSWORD, password)], "")?;
        if !answer.success || answer.text.is_empty() {
            let problem = answer.problem.to_lowercase();
            if problem.contains("master password") || problem.contains("decrypt") {
                let text = "Bitwarden did not open with this master password.";
                return Err(failed("PASSWORD_INVALID", "Bitwarden Could Not Be Opened", text));
            }
            let text = "Bitwarden did not open, but it did not say that the master password is wrong. Try again in a \
                        moment.";
            let failure = failed("UNLOCK_FAILED", "Bitwarden Could Not Be Opened", text);
            return Err(failure.detail(answer.problem).retryable());
        }
        // The key is the last line, there can be news about updates before it.
        let session = answer.text.lines().last().unwrap_or_default().trim().to_owned();
        *self.key() = Some(Key { session, used: Instant::now() });
        say!("[INFO] Bitwarden is open.");
        Ok(())
    }

    /// Forgets the key.
    pub fn lock(&self) {
        *self.key() = None;
    }

    fn items(&self) -> Outcome<Vec<Value>> {
        // Without the internet the entries that are on the computer are shown.
        if !self.ask_vault(&["sync"], "")?.success {
            say!("[WARNING] Bitwarden could not be brought up to date.");
        }
        let answer = self.ask_vault(&["list", "items", "--url", WEBSITE], "")?;
        let items = answer.success.then(|| serde_json::from_str(&answer.text).ok()).flatten();
        // The answer can contain passwords, so it is not part of the details.
        items.ok_or_else(|| {
            failed("LIST_FAILED", "Bitwarden Could Not Be Read", "The entries for Roblox could not be read.")
        })
    }

    /// The entries for Roblox, by name.
    pub fn logins(&self) -> Outcome<Vec<Login>> {
        let mut logins: Vec<Login> = self.items()?.iter().filter_map(login_of).collect();
        logins.sort_by_cached_key(|login| login.username.to_lowercase());
        Ok(logins)
    }

    /// Creates entries or changes the password of existing ones. Everything else in an entry stays.
    pub fn save(&self, accounts: &[(String, String)]) -> Outcome<Saved> {
        let mut items = self.items()?;
        let mut saved = Saved::default();
        for (username, password) in accounts {
            let is_same = |item: &&mut Value| {
                item["login"]["username"].as_str().is_some_and(|name| name.trim().eq_ignore_ascii_case(username))
            };
            let answer = if let Some(item) = items.iter_mut().find(is_same) {
                if item["login"]["password"] == *password.as_str() {
                    saved.same += 1;
                    continue;
                }
                item["login"]["password"] = password.as_str().into();
                let id = item["id"].as_str().unwrap_or_default().to_owned();
                saved.changed += 1;
                self.ask_vault(&["edit", "item", &id], &BASE64.encode(item.to_string()))?
            } else {
                saved.created += 1;
                self.ask_vault(&["create", "item"], &BASE64.encode(new_item(username, password).to_string()))?
            };
            if !answer.success {
                let text = format!("The password of {username} could not be saved in Bitwarden.");
                return Err(failed("SAVE_FAILED", "Bitwarden Could Not Save", &text));
            }
        }
        Ok(saved)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// Plays `bw`: the master password is "open me", and what is written ends in the folder.
    const PROGRAM_TEXT: &str = r#"#!/bin/bash
cd "$(dirname "$0")"; shift
echo "$*" >> calls
[ "$1" = status ] && { echo "{\"status\":\"$(cat status)\"}"; exit; }
if [ "$1" = unlock ]; then
    [ "$RAM_BITWARDEN_PASSWORD" = "offline" ] && { echo "connect ETIMEDOUT" >&2; exit 1; }
    [ "$RAM_BITWARDEN_PASSWORD" = "open me" ] || { echo "Invalid master password." >&2; exit 1; }
    echo "the key"; exit
fi
[ "$BW_SESSION" = "the key" ] || { echo "Vault is locked." >&2; exit 1; }
case "$1" in
    list) cat items ;;
    create) base64 -d > created ;;
    edit) base64 -d > "edited $3" ;;
esac
"#;

    fn bitwarden(folder: &Path) -> Bitwarden {
        let program = folder.join("bw");
        fs::write(&program, PROGRAM_TEXT).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(folder.join("status"), "locked").unwrap();
        fs::write(
            folder.join("items"),
            r#"[{"id":"1","name":"Second","notes":"keep","login":{"username":"zed","password":" p 1"}},
                {"id":"2","name":"First","login":{"username":"Abc","password":"p2"}},
                {"id":"3","name":"Without","login":{"username":"none","password":null}}]"#,
        )
        .unwrap();
        let settings = Settings::new(folder);
        settings.save(PROGRAM, program.display().to_string()).unwrap();
        Bitwarden::new(settings)
    }

    #[test]
    fn passwords_are_read_with_the_master_password() {
        let folder = tempfile::tempdir().unwrap();
        let bitwarden = bitwarden(folder.path());
        assert_eq!(bitwarden.logins().err().unwrap().code, "BITWARDEN_LOCKED");
        assert_eq!(bitwarden.unlock("wrong").unwrap_err().code, "BITWARDEN_PASSWORD_INVALID");
        let failure = bitwarden.unlock("offline").unwrap_err();
        assert_eq!((failure.code.as_str(), failure.detail.as_str()), ("BITWARDEN_UNLOCK_FAILED", "connect ETIMEDOUT"));
        assert!(!bitwarden.is_open());
        bitwarden.unlock("open me").unwrap();
        let logins = bitwarden.logins().unwrap();
        let names: Vec<_> = logins.iter().map(|login| (login.username.as_str(), login.password.as_str())).collect();
        assert_eq!(names, [("Abc", "p2"), ("zed", " p 1")]);
        bitwarden.lock();
        assert!(!bitwarden.is_open());
        fs::write(folder.path().join("status"), "unauthenticated").unwrap();
        assert_eq!(bitwarden.unlock("open me").unwrap_err().code, "BITWARDEN_SIGNED_OUT");
    }

    #[test]
    fn saving_changes_only_the_password() {
        let folder = tempfile::tempdir().unwrap();
        let bitwarden = bitwarden(folder.path());
        bitwarden.unlock("open me").unwrap();
        let accounts = [("ZED", "new one"), ("abc", "p2"), ("fresh", "p3")];
        let saved = bitwarden.save(&accounts.map(|(name, password)| (name.into(), password.into()))).unwrap();
        assert_eq!(saved, Saved { created: 1, changed: 1, same: 1 });
        let read =
            |name: &str| -> Value { serde_json::from_slice(&fs::read(folder.path().join(name)).unwrap()).unwrap() };
        let edited = read("edited 1");
        assert_eq!((&edited["login"]["password"], &edited["notes"]), (&json!("new one"), &json!("keep")));
        let created = read("created");
        assert_eq!((&created["login"]["username"], &created["type"]), (&json!("fresh"), &json!(1)));
        // Other programs can read arguments.
        let calls = fs::read_to_string(folder.path().join("calls")).unwrap();
        for secret in ["open me", "the key", "new one", "p3"] {
            assert!(!calls.contains(secret), "{calls}");
        }
    }
}
