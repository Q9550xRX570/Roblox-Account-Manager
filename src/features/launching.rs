//! Starting Roblox for one or many accounts. Every part of the program that opens a
//! game goes through [`LaunchService`], so only one client starts at a time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use serde_json::Value;

use super::limits::Limits;
use crate::accounts::store::AccountStore;
use crate::core::{Failure, Outcome, Settings, Stop, StopGuard};
use crate::net::{NetError, Request};
use crate::roblox::api::{self, Unanswered};
use crate::roblox::launch::{self, Destination, Launcher, Started};
use crate::say;

/// Codes of failures that every other account would run into as well.
const STOPS_BATCH: [&str; 2] = ["MULTI_ROBLOX_NOT_READY", "MULTI_ROBLOX_STOPPED"];

type Check = Box<dyn Fn() -> Outcome + Send + Sync>;

pub struct LaunchService {
    store: Arc<AccountStore>,
    settings: Settings,
    turn: Mutex<()>,
    /// Several accounts that are started one after the other. Ends itself when all of them are started.
    batches: Mutex<Vec<Stop>>,
    /// Where the accounts went the last time, and when.
    targets: Mutex<HashMap<String, (f64, Destination)>>,
    /// Waits until Multi Roblox allows another client.
    pub gate: Check,
    /// Writes the saved Roblox settings.
    pub prepare: Check,
    /// Frames per second and graphics for each account.
    pub limits: Option<Arc<Limits>>,
}

/// A client that was started and the account it belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launched {
    pub started: Started,
    pub user_id: String,
}

pub fn launch_delay(settings: &Settings) -> Duration {
    Duration::from_secs_f64(settings.number("launch_delay_seconds", 0.5, 0.0..=300.0))
}

impl LaunchService {
    pub fn new(store: Arc<AccountStore>, settings: Settings) -> Self {
        let nothing = || -> Check { Box::new(|| Ok(())) };
        let (turn, batches) = (Mutex::new(()), Mutex::default());
        let (targets, limits) = (Mutex::default(), None);
        Self { store, settings, turn, batches, targets, gate: nothing(), prepare: nothing(), limits }
    }

    fn batches(&self) -> MutexGuard<'_, Vec<Stop>> {
        let mut batches = self.batches.lock().unwrap_or_else(PoisonError::into_inner);
        batches.retain(|batch| !batch.is_stopped());
        batches
    }

    /// Whether some accounts still wait until they are started.
    pub fn is_busy(&self) -> bool {
        !self.batches().is_empty()
    }

    /// Leaves out all accounts that still wait. Returns whether there were any.
    pub fn stop_batches(&self) -> bool {
        let batches = std::mem::take(&mut *self.batches());
        batches.iter().for_each(Stop::stop);
        !batches.is_empty()
    }

    fn launcher(&self) -> Launcher {
        let kind = self.settings.text("roblox_launcher");
        Launcher {
            kind: if kind.is_empty() { "default".into() } else { kind },
            custom_path: self.settings.text("custom_roblox_launcher_path"),
        }
    }

    /// Keeps clients from being started until the result is dropped. Nothing when one is
    /// started right now.
    pub fn pause(&self) -> Option<MutexGuard<'_, ()>> {
        match self.turn.try_lock() {
            Ok(turn) => Some(turn),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    pub fn launch(&self, username: &str, target: &Destination) -> Outcome<Launched> {
        let _turn = self.turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        (self.gate)()?;
        let Some(account) = self.store.get(username) else {
            say!("[ERROR] Account '{username}' not found");
            return Err(Failure::new(
                "ACCOUNT_NOT_FOUND",
                "Account Not Found",
                format!("The account '{username}' is no longer available."),
            ));
        };
        (self.prepare)().inspect_err(|failure| {
            say!("[ERROR] Pre-launch settings apply failed: {} {}", failure.code, failure.message);
        })?;
        if let Some(limits) = &self.limits {
            limits.apply(username);
        }
        let started = launch::launch(username, &account.cookie, target, &self.launcher())?;
        // Roblox accepted the cookie for this launch, so it works.
        let mut targets = self.targets.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        targets.insert(username.to_owned(), (started.time, target.clone()));
        drop(targets);
        let user_id = self.store.record_launch(username, &account.cookie, &started.tracker, started.time);
        Ok(Launched { started, user_id })
    }

    /// When this program has started an account the last time, and where it went.
    pub fn last_target(&self, username: &str) -> Option<(f64, Destination)> {
        self.targets.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(username).cloned()
    }

    /// Starts one account after the other. `action` begins the summary, for example "Joined".
    pub fn launch_all(&self, task: &str, action: &str, usernames: &[String], target: &Destination) -> Outcome {
        let sorted = self.limits.as_ref().map(|limits| limits.sorted(usernames));
        let usernames = sorted.as_deref().unwrap_or(usernames);
        let mut failures: Vec<(&String, Failure)> = Vec::new();
        let mut worked = 0;
        let delay = launch_delay(&self.settings);
        let batch = StopGuard::default();
        if usernames.len() > 1 {
            self.batches().push(batch.0.clone());
        }
        for (index, username) in usernames.iter().enumerate() {
            match self.launch(username, target) {
                Ok(_) => {
                    say!("[SUCCESS] {task} {username}: OK");
                    worked += 1;
                }
                Err(failure) => {
                    say!("[ERROR] {task} {username}: FAIL");
                    if usernames.len() == 1 {
                        return Err(failure);
                    }
                    let stop = STOPS_BATCH.contains(&failure.code.as_str());
                    failures.push((username, failure));
                    if stop {
                        break;
                    }
                }
            }
            let Some(next) = usernames.get(index + 1) else { break };
            if !delay.is_zero() {
                say!("[INFO] Waiting {}s before launching {next}...", delay.as_secs_f64());
            }
            if batch.0.wait(delay) {
                say!("[INFO] {task}: stopped by the user, {next} and the ones after it are not launched.");
                break;
            }
        }
        let summary = format!("{action} {worked}/{} accounts.", usernames.len());
        say!("[INFO] {task} done: {summary}");
        let Some((_, first)) = failures.first() else { return Ok(()) };
        let lines: Vec<String> = failures
            .iter()
            .map(|(username, failure)| format!("{username}: {} - {}", failure.code, failure.message))
            .collect();
        let result = if worked > 0 {
            Failure::new("PARTIAL_LAUNCH_FAILURE", "Some Accounts Failed to Launch", summary)
        } else {
            first.clone()
        };
        Err(result.detail(lines.join("\n")))
    }

    /// Joins the game another player is in. `found` is called when Roblox knows the player.
    pub fn join_user(&self, usernames: &[String], target: &str, found: impl FnOnce()) -> Outcome {
        say!("[INFO] join_user: {} accounts -> join {target}", usernames.len());
        let fail = |code: &str, title: &str, message: String| {
            say!("[WARNING] join_user: {message}");
            Failure::new(code, title, message)
        };
        let user_id = api::user_id_of(target).ok_or_else(|| {
            fail(
                "TARGET_USER_NOT_FOUND",
                "Roblox User Not Found",
                format!("Could not find user ID for '{target}'."),
            )
        })?;
        found();
        let first = usernames.first().map(String::as_str).unwrap_or_default();
        let cookie = self.store.get(first).map(|account| account.cookie).filter(|cookie| !cookie.is_empty());
        let cookie = cookie.ok_or_else(|| {
            fail(
                "COOKIE_MISSING",
                "Account Cookie Missing",
                format!("No cookie found for account {first} to check presence."),
            )
        })?;
        let presence = api::presence(user_id, &cookie).map_err(|problem| match problem {
            Unanswered::SignedOut => fail(
                "COOKIE_INVALID",
                "Account Cookie Invalid",
                format!("Roblox rejected the cookie of {first}. Re-add or re-import the account."),
            ),
            Unanswered::Limited(_) => fail(
                "RATE_LIMITED",
                "Roblox Rate Limit",
                "Roblox temporarily rate-limited the request. Wait a moment and try again.".into(),
            )
            .retryable(),
            Unanswered::NoAnswer => fail(
                "PRESENCE_REQUEST_FAILED",
                "Presence Could Not Be Checked",
                format!("Could not fetch presence data for {target}."),
            )
            .retryable(),
        })?;
        if !presence.in_game {
            return Err(fail("TARGET_NOT_IN_GAME", "User Is Not In Game", format!("{target} is not in a game.")));
        }
        let place_id = presence.place_id.ok_or_else(|| {
            fail(
                "TARGET_PLACE_HIDDEN",
                "Place ID Is Hidden",
                format!("{target} is in a game, but their Place ID is hidden."),
            )
        })?;
        let target = Destination {
            place_id: place_id.to_string(),
            job_id: presence.game_id.unwrap_or_default(),
            ..Destination::default()
        };
        self.launch_all("join_user", "Joined", usernames, &target)
    }

    /// Joins the public server with the fewest players.
    pub fn join_small_server(&self, usernames: &[String], place_id: &str) -> Outcome {
        say!("[INFO] join_small_server: {} accounts -> place {place_id}", usernames.len());
        let job_id = smallest_server(place_id, 1)?;
        let target = Destination { place_id: place_id.into(), job_id, ..Destination::default() };
        self.launch_all("join_small_server", "Joined", usernames, &target)
    }

    /// Joins one public server that has room for all accounts.
    pub fn join_same_server(&self, usernames: &[String], place_id: &str) -> Outcome {
        say!("[INFO] join_same_server: {} accounts -> place {place_id}", usernames.len());
        let job_id = smallest_server(place_id, usernames.len() as i64)?;
        let target = Destination { place_id: place_id.into(), job_id, ..Destination::default() };
        self.launch_all("join_same_server", "Joined", usernames, &target)
    }
}

/// The public server with the fewest players that has room for `room` more.
fn smallest_server(place_id: &str, room: i64) -> Outcome<String> {
    if !crate::roblox::is_place_id(place_id) {
        return Err(Failure::new(
            "PLACE_ID_INVALID",
            "Invalid Place ID",
            "The Place ID can only contain digits.",
        ));
    }
    let failed = |detail: String| {
        Failure::new(
            "SERVER_LIST_FAILED",
            "Server List Could Not Be Loaded",
            "Roblox could not return the public server list.",
        )
        .detail(detail)
        .retryable()
    };
    let url = format!("https://games.roblox.com/v1/games/{place_id}/servers/Public?sortOrder=Asc&limit=100");
    let reply = Request::get(&url).timeout(10).send().map_err(|error| match error {
        NetError::Timeout(detail) => Failure::new(
            "SERVER_LIST_TIMEOUT",
            "Server List Timed Out",
            "Roblox did not return the server list in time.",
        )
        .detail(detail)
        .retryable(),
        error => failed(error.to_string()),
    })?;
    if !reply.ok() {
        return Err(failed(format!("HTTP {}", reply.status)));
    }
    let answer = reply.json().map_err(|error| failed(error.to_string()))?;
    let number = |server: &Value, key: &str| server.get(key).and_then(Value::as_i64);
    let servers = answer.get("data").and_then(Value::as_array).into_iter().flatten();
    let free = servers.filter(|server| {
        number(server, "playing").unwrap_or(0) + room <= number(server, "maxPlayers").unwrap_or(1)
    });
    let smallest = free.min_by_key(|server| number(server, "playing").unwrap_or(999));
    let Some((server, job_id)) = smallest.and_then(|server| Some((server, server.get("id")?.as_str()?)))
    else {
        say!("[WARNING] join_small_server: No joinable servers found for place {place_id}");
        return Err(Failure::new(
            "NO_JOINABLE_SERVER",
            "No Available Server",
            if room > 1 {
                format!("No public server of this game has room for {room} accounts.")
            } else {
                "No joinable public server was found for this game.".into()
            },
        )
        .retryable());
    };
    say!(
        "[INFO] join_small_server: Joining server {job_id} ({}/{} players)",
        number(server, "playing").unwrap_or(0),
        number(server, "maxPlayers").unwrap_or(0)
    );
    Ok(job_id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, set};

    fn service(folder: &std::path::Path) -> LaunchService {
        let store = AccountStore::open(folder, None).unwrap();
        for name in ["A", "B", "C"] {
            store.insert(name, serde_json::Map::new(), false).unwrap();
        }
        let settings = Settings::new(folder);
        settings.save("launch_delay_seconds", 0).unwrap();
        LaunchService::new(Arc::new(store), settings)
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn failures_of_a_batch_are_summarized() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        set(|_| reply(500, ""));
        let failure = service
            .launch_all("join", "Joined", &names(&["A", "gone"]), &Destination::default())
            .unwrap_err();
        assert_eq!(failure.detail.lines().count(), 2);
        assert!(failure.detail.ends_with("gone: ACCOUNT_NOT_FOUND - The account 'gone' is no longer available."));
        let single = service.launch_all("join", "Joined", &names(&["gone"]), &Destination::default());
        assert_eq!(single.unwrap_err().code, "ACCOUNT_NOT_FOUND");
    }

    #[test]
    fn a_closed_gate_ends_the_batch() {
        let folder = tempfile::tempdir().unwrap();
        let mut service = service(folder.path());
        service.gate = Box::new(|| Err(Failure::new("MULTI_ROBLOX_STOPPED", "T", "M")));
        let failure =
            service.launch_all("join", "Joined", &names(&["A", "B", "C"]), &Destination::default()).unwrap_err();
        assert_eq!((failure.code.as_str(), failure.detail.lines().count()), ("MULTI_ROBLOX_STOPPED", 1));
    }

    #[test]
    fn the_rest_of_a_batch_can_be_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        service.settings.save("launch_delay_seconds", 60).unwrap();
        assert!(!service.is_busy() && !service.stop_batches());
        let start = |accounts: &[&str]| {
            set(|_| reply(500, ""));
            service.launch_all("join", "Joined", &names(accounts), &Destination::default()).unwrap_err()
        };
        std::thread::scope(|scope| {
            let batch = scope.spawn(|| start(&["A", "B", "C"]));
            while !service.is_busy() {
                std::thread::yield_now();
            }
            assert!(service.stop_batches());
            assert!(!service.is_busy());
            assert_eq!(batch.join().unwrap().detail.lines().count(), 1);
        });
        // One account has nothing that waits, and a batch that has ended is forgotten.
        start(&["A"]);
        service.settings.save("launch_delay_seconds", 0).unwrap();
        assert_eq!(start(&["A", "B"]).detail.lines().count(), 2);
        assert!(!service.is_busy());
    }

    #[test]
    fn the_smallest_server_with_room_is_joined() {
        set(|_| {
            reply(
                200,
                r#"{"data":[{"id":"full","playing":2,"maxPlayers":2},{"id":"b","playing":9,"maxPlayers":10},
                    {"id":"a","playing":3,"maxPlayers":10}]}"#,
            )
        });
        assert_eq!(smallest_server("1", 1).unwrap(), "a");
        assert_eq!(smallest_server("1", 7).unwrap(), "a");
        let failure = smallest_server("1", 8).unwrap_err();
        assert_eq!((failure.code.as_str(), failure.message.contains("8 accounts")), ("NO_JOINABLE_SERVER", true));
        set(|_| reply(200, r#"{"data":[]}"#));
        assert_eq!(smallest_server("1", 1).unwrap_err().code, "NO_JOINABLE_SERVER");
        set(|_| reply(429, ""));
        assert_eq!(smallest_server("1", 1).unwrap_err().code, "SERVER_LIST_FAILED");
        assert_eq!(smallest_server("x&y", 1).unwrap_err().code, "PLACE_ID_INVALID");
    }

    #[test]
    fn only_users_that_exist_are_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        for (answer, code, is_known) in [
            (r#"{"data":[]}"#, "TARGET_USER_NOT_FOUND", false),
            (r#"{"data":[{"id":7}]}"#, "COOKIE_MISSING", true),
        ] {
            set(move |_| reply(200, answer));
            let mut found = false;
            let failure = service.join_user(&names(&["A"]), "Someone", || found = true).unwrap_err();
            assert_eq!((failure.code.as_str(), found), (code, is_known));
        }
    }
}
