//! Finds out which accounts have Roblox Plus.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::accounts::store::{AccountStore, user_id};
use crate::net::Request;
use crate::say;

const FIELD: &str = "roblox_plus";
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

fn numeric_id(record: &Value) -> Option<u64> {
    user_id(record.as_object()?)?.parse().ok()
}

impl PlusChecker {
    pub fn new(store: Arc<AccountStore>) -> Self {
        Self { store, state: Mutex::default() }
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
        let records = self.store.records();
        let asked: Vec<u64> = records
            .values()
            .filter(|record| !only_new || record.get(FIELD).is_none())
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
            let changed = checker.apply(&found);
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

    fn apply(&self, found: &HashMap<u64, bool>) -> bool {
        let before = self.store.version();
        let saved = self.store.change(|accounts| {
            for record in accounts.values_mut() {
                let plus = numeric_id(record).and_then(|id| found.get(&id));
                if let (Some(plus), Some(record)) = (plus, record.as_object_mut()) {
                    record.insert(FIELD.into(), (*plus).into());
                }
            }
        });
        if let Err(error) = saved {
            say!("[WARNING] Roblox Plus status could not be saved: {error}");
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
        let checker = PlusChecker::new(store.clone());
        assert!(checker.apply(&request(&[1, 2])));
        assert_eq!(store.get("A").unwrap().roblox_plus, Some(true));
        assert_eq!(store.get("B").unwrap().roblox_plus, None);
        assert!(!checker.apply(&HashMap::from([(1, true)])));
    }
}
