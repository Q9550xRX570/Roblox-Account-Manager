//! Checks whether the saved cookies still work, and reads pasted ones.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use chrono::{DateTime, Local};
use serde_json::Value;

use super::notices::Notice;
use crate::accounts::store::{AccountStore, Record};
use crate::core::{Failure, Outcome, Settings, Stop};
use crate::net::Request;
use crate::roblox::api;
use crate::say;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Valid,
    Invalid,
    /// Roblox did not give a clear answer.
    Unknown,
}

struct Answer {
    status: Status,
    detail: String,
    /// Roblox asks to stop for now.
    limited: bool,
}

const ATTEMPTS: usize = 2;

fn check(cookie: &str) -> Answer {
    let mut refused = 0;
    let mut detail = String::from("No response from Roblox.");
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(if cfg!(test) { 0 } else { 750 }));
        }
        let request = Request::get("https://users.roblox.com/v1/users/authenticated").cookie(cookie).timeout(8);
        match request.send().map(|reply| reply.status) {
            Ok(200) => return Answer { status: Status::Valid, detail: String::new(), limited: false },
            Ok(429) => {
                let detail = "Roblox rate limited validation with HTTP 429.".into();
                return Answer { status: Status::Unknown, detail, limited: true };
            }
            Ok(status) => {
                refused += usize::from(status == 401 || status == 403);
                detail = format!("Roblox returned HTTP {status}.");
            }
            Err(error) => detail = error.to_string(),
        }
    }
    let status = if refused == ATTEMPTS { Status::Invalid } else { Status::Unknown };
    Answer { status, detail, limited: false }
}

pub struct CookieChecker {
    store: Arc<AccountStore>,
    settings: Settings,
    running: AtomicBool,
    stop: Stop,
    /// Results of this session.
    last: Mutex<HashMap<String, (Status, DateTime<Local>)>>,
    /// Called for an account that has to sign in again.
    pub alarm: Box<dyn Fn(Notice) + Send + Sync>,
}

impl CookieChecker {
    pub fn new(store: Arc<AccountStore>, settings: Settings) -> Self {
        let (running, stop, last) = (AtomicBool::new(false), Stop::new(), Mutex::default());
        Self { store, settings, running, stop, last, alarm: Box::new(|_| {}) }
    }

    pub fn last(&self, username: &str) -> Option<(Status, DateTime<Local>)> {
        self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(username).copied()
    }

    pub fn stop(&self) {
        self.stop.stop();
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Checks one account after the other in the background, all of them without a list.
    /// Returns `false` when a check is running already.
    pub fn start(
        self: &Arc<Self>,
        usernames: Option<Vec<String>>,
        progress: impl Fn() + Send + 'static,
        done: impl FnOnce(Vec<Status>) + Send + 'static,
    ) -> bool {
        if self.running.swap(true, Ordering::AcqRel) {
            return false;
        }
        let checker = self.clone();
        let work = move || {
            let results = checker.run(usernames, &progress);
            checker.running.store(false, Ordering::Release);
            if !checker.stop.is_stopped() {
                done(results);
            }
        };
        let started = thread::Builder::new().name("cookie-check".into()).spawn(work).is_ok();
        if !started {
            self.running.store(false, Ordering::Release);
        }
        started
    }

    fn run(&self, usernames: Option<Vec<String>>, progress: &dyn Fn()) -> Vec<Status> {
        let pause = self.settings.number("cookie_validation_delay_seconds", 1.5, 0.5..=60.0);
        let usernames = usernames.unwrap_or_else(|| self.store.names());
        let mut results = vec![Status::Unknown; usernames.len()];
        let (mut checked, mut invalid, mut unknown) = (0, 0, 0);
        let mut unsaved = false;
        for (username, result) in usernames.iter().zip(&mut results) {
            if self.stop.is_stopped() {
                break;
            }
            let Some(account) = self.store.get(username).filter(|account| !account.cookie.is_empty()) else {
                continue;
            };
            let answer = check(&account.cookie);
            *result = answer.status;
            checked += 1;
            let updated = self.remember(username, &account.cookie, answer.status);
            unsaved |= updated;
            match answer.status {
                Status::Valid if updated && account.cookie_valid == Some(false) => {
                    say!("[INFO] Cookie validation: {username} is valid again.");
                }
                Status::Valid => {}
                Status::Invalid => {
                    invalid += 1;
                    say!("[WARNING] Cookie validation: {username} received repeated unauthorized responses.");
                    (self.alarm)(Notice::SignIn { account: username.clone(), cookie: account.cookie.clone() });
                    if updated {
                        unsaved = !self.save();
                    }
                }
                Status::Unknown => {
                    unknown += 1;
                    say!(
                        "[WARNING] Cookie validation: could not verify {username}. {} The account was not \
                         marked invalid.",
                        answer.detail
                    );
                }
            }
            self.last
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(username.clone(), (answer.status, Local::now()));
            progress();
            if answer.limited {
                say!("[WARNING] Cookie validation paused because Roblox returned HTTP 429.");
                break;
            }
            if self.stop.wait(Duration::from_secs_f64(pause)) {
                break;
            }
        }
        if unsaved {
            self.save();
        }
        say!("[INFO] Cookie validation complete: checked {checked}, invalid {invalid}, unknown {unknown}.");
        results
    }

    /// Notes a clear answer. An answer for an old cookie says nothing about a new one.
    fn remember(&self, username: &str, cookie: &str, status: Status) -> bool {
        if status == Status::Unknown {
            return false;
        }
        self.store.change_unsaved(|accounts| {
            let Some(record) = accounts.get_mut(username).and_then(Value::as_object_mut) else {
                return false;
            };
            let valid = Value::Bool(status == Status::Valid);
            if record.get("cookie").and_then(Value::as_str) != Some(cookie)
                || (record.get("cookie_valid") == Some(&valid) && !record.contains_key("valid"))
            {
                return false;
            }
            record.insert("cookie_valid".into(), valid);
            record.shift_remove("valid");
            true
        })
    }

    fn save(&self) -> bool {
        self.store
            .save_now()
            .inspect_err(|error| say!("[WARNING] Cookie validation statuses could not be saved: {error}"))
            .is_ok()
    }
}

/// How every cookie begins. The rest of the warning is not checked, Roblox could change it.
const MARKER: &str = crate::net::COOKIE_START;

fn trimmed(text: &str) -> &str {
    text.trim().trim_matches('"').trim_matches('\'').trim()
}

/// Several cookies can be pasted at once, each one starts with Roblox's warning.
pub fn split_bundle(text: &str) -> Vec<String> {
    let text = trimmed(text);
    if text.is_empty() {
        return Vec::new();
    }
    let starts: Vec<usize> = text.match_indices(MARKER).map(|(at, _)| at).collect();
    if starts.is_empty() {
        return vec![text.to_owned()];
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    starts.iter().zip(ends).map(|(start, end)| trimmed(&text[*start..end]).to_owned()).collect()
}

/// Whether the text has the warning and something behind it, `_|WARNING:-...|_...`.
fn is_cookie(text: &str) -> bool {
    let parts = text.strip_prefix(MARKER).and_then(|rest| rest.split_once("|_"));
    parts.is_some_and(|(_, value)| !value.is_empty())
}

/// Adds the account of a cookie. Returns its name.
fn import_one(store: &AccountStore, cookie: &str, save: bool) -> Outcome<String> {
    let cookie = cookie.trim();
    if cookie.is_empty() {
        return Err(Failure::new(
            "COOKIE_MISSING",
            "Cookie Missing",
            "Paste a Roblox security cookie before importing.",
        ));
    }
    if !is_cookie(cookie) {
        say!("[ERROR] Invalid cookie format");
        return Err(Failure::new(
            "COOKIE_FORMAT_INVALID",
            "Invalid Cookie Format",
            "The provided text is not a Roblox security cookie.",
        ));
    }
    let user = api::authenticated_user(cookie).ok_or_else(|| {
        say!("[ERROR] Failed to get username from cookie");
        Failure::new(
            "COOKIE_ACCOUNT_LOOKUP_FAILED",
            "Account Could Not Be Identified",
            "Roblox did not return an account for this cookie.",
        )
        .retryable()
    })?;
    api::validate_cookie(cookie)
        .inspect_err(|failure| say!("[ERROR] Cookie validation failed: {}", failure.code))?;
    let record = new_record(&user.name, cookie, user.id, "");
    store.insert(&user.name, record, save).map_err(import_failed)?;
    say!("[SUCCESS] Successfully imported account: {}", user.name);
    Ok(user.name)
}

fn import_failed(error: impl std::fmt::Display) -> Failure {
    say!("[ERROR] Failed to import account: {error}");
    Failure::new(
        "COOKIE_IMPORT_FAILED",
        "Cookie Import Failed",
        "The account could not be imported. Check the Console tab or session log.",
    )
    .detail(error.to_string())
}

/// What is saved for a new account.
pub fn new_record(username: &str, cookie: &str, user_id: u64, password: &str) -> Record {
    let entries = [
        ("username", Value::from(username)),
        ("cookie", cookie.into()),
        ("user_id", user_id.into()),
        ("password", password.into()),
        ("added_date", Local::now().format("%Y-%m-%d %H:%M:%S").to_string().into()),
        ("note", "".into()),
        ("avatar_url", "".into()),
        ("cookie_valid", true.into()),
    ];
    entries.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// Adds the accounts of pasted cookies. Returns what to tell the user.
pub fn import(store: &AccountStore, text: &str) -> Outcome<String> {
    let cookies = split_bundle(text);
    match cookies.as_slice() {
        [] => Err(Failure::new("ACCOUNT_ADD_FAILED", "Account Could Not Be Added", "No cookie data provided.")),
        [cookie] => import_one(store, cookie, true),
        _ => {
            let mut names = Vec::new();
            let mut first_failure = None;
            for cookie in &cookies {
                match import_one(store, cookie, false) {
                    Ok(name) => names.push(name),
                    Err(failure) => {
                        first_failure.get_or_insert(failure);
                    }
                }
            }
            if names.is_empty() {
                return Err(first_failure.unwrap_or_default());
            }
            store.save_now().map_err(import_failed)?;
            Ok(format!("Imported {}/{} account(s). {}", names.len(), cookies.len(), names.join(", ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, set};

    #[test]
    fn bundles_are_split_at_the_warning() {
        assert_eq!(split_bundle("  "), Vec::<String>::new());
        assert_eq!(split_bundle("\"abc\""), ["abc"]);
        assert_eq!(split_bundle("_|WARNING:-a|_1 \n'_|WARNING:-b|_2'"), ["_|WARNING:-a|_1", "_|WARNING:-b|_2"]);
    }

    #[test]
    fn only_two_refusals_make_a_cookie_invalid() {
        let results = |statuses: &'static [u16]| {
            let mut statuses = statuses.iter();
            set(move |_| reply(*statuses.next().unwrap(), "{}"));
            let answer = check("c");
            (answer.status, answer.limited)
        };
        assert_eq!(results(&[200]), (Status::Valid, false));
        assert_eq!(results(&[401, 200]), (Status::Valid, false));
        assert_eq!(results(&[401, 403]), (Status::Invalid, false));
        assert_eq!(results(&[500, 401]), (Status::Unknown, false));
        assert_eq!(results(&[429]), (Status::Unknown, true));
    }

    #[test]
    fn results_are_saved_for_the_checked_cookie_only() {
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        store.insert("A", new_record("A", "one", 1, ""), true).unwrap();
        let settings = Settings::new(folder.path());
        settings.save("cookie_validation_delay_seconds", 0.5).unwrap();
        let checker = CookieChecker::new(store.clone(), settings);
        set(|_| reply(401, ""));
        assert_eq!(checker.run(None, &|| {}), [Status::Invalid]);
        assert_eq!(store.get("A").unwrap().cookie_valid, Some(false));
        assert_eq!(checker.last("A").unwrap().0, Status::Invalid);
        assert!(!checker.remember("A", "two", Status::Valid));
        assert!(checker.remember("A", "one", Status::Valid));
    }

    #[test]
    fn incomplete_cookies_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let store = AccountStore::open(folder.path(), None).unwrap();
        assert_eq!(import(&store, "").unwrap_err().code, "ACCOUNT_ADD_FAILED");
        for text in ["_|WARNING:-short", "_|WARNING:-DO-NOT-SHARE-THIS.|_", "abc"] {
            assert_eq!(import(&store, text).unwrap_err().code, "COOKIE_FORMAT_INVALID", "{text}");
        }
    }

    #[test]
    fn the_warning_can_have_another_text() {
        let folder = tempfile::tempdir().unwrap();
        let store = AccountStore::open(folder.path(), None).unwrap();
        store.insert("A", new_record("A", "old", 7, "secret"), true).unwrap();
        set(|_| reply(200, r#"{"id": 7, "name": "A"}"#));
        for cookie in ["_|WARNING:-DO-NOT-SHARE-THIS.--Something|_ABC", "_|WARNING:-New-text|_DEF"] {
            assert!(import(&store, cookie).is_ok());
            let account = store.get("A").unwrap();
            assert_eq!((account.cookie.as_str(), account.password.as_str()), (cookie, "secret"));
        }
    }
}
