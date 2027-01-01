//! Finds out which accounts have Roblox Plus or the older Roblox Premium.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::accounts::store::{AccountStore, user_id};
use crate::core::Settings;
use crate::net::Request;
use crate::say;

const FIELD: &str = "roblox_plus";
const PREMIUM: &str = "roblox_premium";
/// Settings that show the badges.
pub const SHOWS_PLUS: &str = "show_plus_badge";
pub const SHOWS_PREMIUM: &str = "show_premium_badge";
/// Roblox tells Premium for one account at a time.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 300 });
/// Pause after Roblox could not be reached.
const RETRY_AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    running: bool,
    /// An account was added in the meantime.
    again: bool,
    /// The first check asks for every account, later ones only for new accounts.
    checked_all: bool,
    failed_at: Option<Instant>,
}

pub struct PlusChecker {
    store: Arc<AccountStore>,
    settings: Settings,
    state: Mutex<State>,
}

fn request(user_ids: &[u64]) -> HashMap<u64, bool> {
    let mut found = HashMap::new();
    for batch in user_ids.chunks(100) {
        let url = "https://apis.roblox.com/user-profile-api/v1/user/profiles/get-profiles";
        let body = json!({"userIds": batch, "fields": ["hasRobloxSubscription"]});
        let reply = match Request::post(url).json(&body).timeout(8).send() {
            Ok(reply) if reply.status == 200 => reply,
            Ok(reply) => {
                say!("[WARNING] Roblox Plus check failed: HTTP {}", reply.status);
                continue;
            }
            Err(error) => {
                say!("[WARNING] Roblox Plus check failed: {error}");
                continue;
            }
        };
        let answer = reply.json().unwrap_or_default();
        for profile in answer.get("profileDetails").and_then(Value::as_array).into_iter().flatten() {
            let id = profile.get("userId").and_then(Value::as_u64);
            let plus = profile.get("hasRobloxSubscription").and_then(Value::as_bool);
            if let (Some(id), Some(plus)) = (id, plus) {
                found.insert(id, plus);
            }
        }
    }
    found
}

/// Who has Premium. Roblox does not sell it any more, but who has it keeps it.
fn request_premium(user_ids: &[u64]) -> HashMap<u64, bool> {
    let mut found = HashMap::new();
    for (index, id) in user_ids.iter().enumerate() {
        if index > 0 {
            thread::sleep(PAUSE);
        }
        let url = "https://apis.roblox.com/profile-platform-api/v1/profiles/get";
        let components = json!([{"component": "UserProfileHeader"}]);
        let body = json!({"profileId": id.to_string(), "profileType": "User", "components": components});
        let problem = match Request::post(url).json(&body).timeout(8).send() {
            Ok(reply) if reply.status == 200 => {
                let answer = reply.json().unwrap_or_default();
                if let Some(premium) = answer["components"]["UserProfileHeader"]["isPremium"].as_bool() {
                    found.insert(*id, premium);
                }
                continue;
            }
            Ok(reply) => format!("HTTP {}", reply.status),
            Err(error) => error.to_string(),
        };
        // The others would not get an answer either. They are asked at the next start.
        say!("[WARNING] Roblox Premium check failed: {problem}");
        break;
    }
    found
}

fn numeric_id(record: &Value) -> Option<u64> {
    user_id(record.as_object()?)?.parse().ok()
}

/// Whether nobody has asked for an account yet. The badge of Premium can also be turned on later.
fn is_unknown(record: &Value, shows_premium: bool) -> bool {
    match record.get(FIELD) {
        None => true,
        Some(plus) => shows_premium && *plus == false && record.get(PREMIUM).is_none(),
    }
}

impl PlusChecker {
    pub fn new(store: Arc<AccountStore>, settings: Settings) -> Self {
        Self { store, settings, state: Mutex::default() }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Asks Roblox in the background. `done` runs when something changed.
    pub fn sync(self: &Arc<Self>, done: impl Fn() + Send + 'static) {
        let mut state = self.state();
        if state.running {
            state.again = true;
            return;
        }
        if state.failed_at.is_some_and(|at| at.elapsed() < RETRY_AFTER) {
            return;
        }
        let only_new = state.checked_all;
        let shows_premium = self.settings.flag(SHOWS_PREMIUM, true);
        let records = self.store.records();
        let asked: Vec<u64> = records
            .values()
            .filter(|record| !only_new || is_unknown(record, shows_premium))
            .filter_map(numeric_id)
            .collect();
        if asked.is_empty() {
            return;
        }
        state.running = true;
        drop(state);
        let checker = self.clone();
        let work = move || {
            let found = request(&asked);
            let mut changed = checker.apply(FIELD, &found);
            // Who has both only shows Plus, like on the website.
            let others: Vec<u64> = asked.iter().filter(|id| found.get(id) == Some(&false)).copied().collect();
            if shows_premium && !others.is_empty() {
                changed |= checker.apply(PREMIUM, &request_premium(&others));
            }
            let mut state = checker.state();
            state.running = false;
            if found.is_empty() {
                state.failed_at = Some(Instant::now());
            } else {
                state.checked_all = true;
            }
            let again = std::mem::take(&mut state.again);
            drop(state);
            if changed {
                done();
            }
            if again {
                checker.sync(done);
            }
        };
        if thread::Builder::new().name("roblox-plus".into()).spawn(work).is_err() {
            self.state().running = false;
        }
    }

    fn apply(&self, field: &str, found: &HashMap<u64, bool>) -> bool {
        let before = self.store.version();
        let saved = self.store.change(|accounts| {
            for record in accounts.values_mut() {
                let has = numeric_id(record).and_then(|id| found.get(&id));
                if let (Some(has), Some(record)) = (has, record.as_object_mut()) {
                    record.insert(field.into(), (*has).into());
                }
            }
        });
        if let Err(error) = saved {
            say!("[WARNING] The membership could not be saved: {error}");
        }
        self.store.version() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::cookies::new_record;
    use crate::net::testing::{reply, set};

    #[test]
    fn answers_are_matched_by_user_id() {
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        store.insert("A", new_record("A", "c", 1, ""), false).unwrap();
        store.insert("B", new_record("B", "c", 2, ""), false).unwrap();
        set(|_| {
            reply(
                200,
                r#"{"profileDetails":[{"userId":1,"hasRobloxSubscription":true},
                    {"userId":2,"hasRobloxSubscription":null}]}"#,
            )
        });
        let checker = PlusChecker::new(store.clone(), Settings::new(folder.path()));
        assert!(checker.apply(FIELD, &request(&[1, 2])));
        assert_eq!(store.get("A").unwrap().roblox_plus, Some(true));
        assert_eq!(store.get("B").unwrap().roblox_plus, None);
        assert!(!checker.apply(FIELD, &HashMap::from([(1, true)])));

        // Parts of a real answer. After a problem nobody else is asked.
        set(|request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            match body["profileId"].as_str() {
                Some("2") => reply(200, r#"{"components":{"UserProfileHeader":{"userId":2,"isPremium":true}}}"#),
                Some("1") => reply(200, r#"{"components":{"UserProfileHeader":{"userId":1,"isPremium":false}}}"#),
                _ => reply(429, ""),
            }
        });
        assert_eq!(request_premium(&[3, 2]), HashMap::new());
        assert!(checker.apply(PREMIUM, &request_premium(&[1, 2, 3])));
        assert_eq!(store.get("B").unwrap().roblox_premium, Some(true));
        assert_eq!(store.get("A").unwrap().roblox_premium, Some(false));
    }
}
