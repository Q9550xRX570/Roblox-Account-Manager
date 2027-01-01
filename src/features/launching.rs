//! Starting Roblox for one or many accounts. Every part of the program that opens a
//! game goes through [`LaunchService`], so only one client starts at a time.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use super::limits::Limits;
use super::nearest;
use super::server_ping::Pings;
use crate::accounts::store::AccountStore;
use crate::core::{Failure, Outcome, Settings, Stop, StopGuard};
use crate::roblox::api::{self, Unanswered};
use crate::roblox::launch::{self, Destination, Launcher, Started};
use crate::roblox::servers;
use crate::say;

/// Codes of failures that every other account would run into as well.
pub(super) const STOPS_BATCH: [&str; 2] = ["MULTI_ROBLOX_NOT_READY", "MULTI_ROBLOX_STOPPED"];

type Check = Box<dyn Fn() -> Outcome + Send + Sync>;

/// Who starts an account.
#[derive(Clone, Copy)]
enum By<'a> {
    User,
    /// The schedule, with the name of its preset.
    Schedule(&'a str),
    /// Auto-Rejoin, for whoever was the last one.
    Rejoin,
}

/// Everything that tells which client belongs to a launch.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheduled {
    pub user_id: String,
    /// The number in the command line of the client.
    pub tracker: String,
    /// When it was launched, in seconds since 1970.
    pub time: f64,
}

pub struct LaunchService {
    store: Arc<AccountStore>,
    settings: Settings,
    turn: Mutex<()>,
    /// Several accounts that are started one after the other. Ends itself when all of them are started.
    batches: Mutex<Vec<Stop>>,
    /// Where the accounts went the last time, when, and the number of the launch.
    targets: Mutex<HashMap<String, (f64, Destination, String)>>,
    /// The last launch for the schedule, by preset and account.
    scheduled: Mutex<HashMap<(String, String), Scheduled>>,
    /// Waits until Multi Roblox allows another client.
    pub gate: Check,
    /// Writes the saved Roblox settings.
    pub prepare: Check,
    /// Frames per second and graphics for each account.
    pub limits: Option<Arc<Limits>>,
    /// How far servers are away.
    pub pings: Arc<Pings>,
    searching: AtomicBool,
    /// Accounts somebody brings to a server right now, Auto-Rejoin leaves them alone.
    held: Mutex<HashSet<String>>,
}

/// The accounts are free again when this is dropped.
pub struct Held<'a> {
    service: &'a LaunchService,
    usernames: Vec<String>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut held = self.service.held();
        self.usernames.iter().for_each(|name| _ = held.remove(name));
    }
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
        let (targets, scheduled, limits, pings) = (Mutex::default(), Mutex::default(), None, Arc::default());
        let (gate, prepare, searching) = (nothing(), nothing(), AtomicBool::new(false));
        Self { store, settings, turn, batches, targets, scheduled, gate, prepare, limits, pings, searching, held: Mutex::default() }
    }

    fn held(&self) -> MutexGuard<'_, HashSet<String>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps Auto-Rejoin away from accounts until the result is dropped.
    pub fn hold(&self, usernames: &[String]) -> Held<'_> {
        self.held().extend(usernames.iter().cloned());
        Held { service: self, usernames: usernames.to_vec() }
    }

    pub fn is_held(&self, username: &str) -> bool {
        self.held().contains(username)
    }

    /// Begins work that "Stop Launching" ends.
    pub fn begin(&self) -> StopGuard {
        let stop = StopGuard::default();
        self.batches().push(stop.0.clone());
        stop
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

    /// Starts an account again, for Auto-Rejoin.
    pub fn launch(&self, username: &str, target: &Destination) -> Outcome<Launched> {
        self.start(username, target, By::Rejoin)
    }

    /// Starts an account for the user, like one of [`Self::launch_all`].
    pub fn send(&self, username: &str, target: &Destination) -> Outcome<Scheduled> {
        let launched = self.start(username, target, By::User)?;
        let Started { tracker, time } = launched.started;
        Ok(Scheduled { user_id: launched.user_id, tracker, time })
    }

    /// The order in which accounts are started.
    pub fn order(&self, usernames: &[String]) -> Vec<String> {
        self.limits.as_ref().map_or_else(|| usernames.to_vec(), |limits| limits.sorted(usernames))
    }

    fn start(&self, username: &str, target: &Destination, by: By) -> Outcome<Launched> {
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
        let last = (started.time, target.clone(), started.tracker.clone());
        let before = targets.insert(username.to_owned(), last).map(|(.., tracker)| tracker);
        drop(targets);
        let user_id = self.store.record_launch(username, &account.cookie, &started.tracker, started.time);
        let launch = Scheduled { user_id: user_id.clone(), tracker: started.tracker.clone(), time: started.time };
        let mut scheduled = self.scheduled();
        match by {
            By::User => {}
            By::Schedule(preset) => _ = scheduled.insert((preset.to_owned(), username.to_owned()), launch),
            By::Rejoin => {
                let is_same = |name: &str, last: &Scheduled| name == username && before.as_ref() == Some(&last.tracker);
                let same = scheduled.iter_mut().filter(|((_, name), last)| is_same(name, last));
                same.for_each(|(_, last)| *last = launch.clone());
            }
        }
        drop(scheduled);
        Ok(Launched { started, user_id })
    }

    fn scheduled(&self) -> MutexGuard<'_, HashMap<(String, String), Scheduled>> {
        self.scheduled.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends a preset of the schedule. Returns its launch of each account, and whether the account was not launched by
    /// somebody else after it.
    pub fn end_scheduled(&self, preset: &str) -> Vec<(String, Scheduled, bool)> {
        let ended: Vec<_> = self.scheduled().extract_if(|(name, _), _| name == preset).collect();
        let targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        let ended = ended.into_iter().map(|((_, username), launch)| {
            let is_last = targets.get(&username).is_none_or(|(.., tracker)| *tracker == launch.tracker);
            (username, launch, is_last)
        });
        ended.collect()
    }

    /// When this program has started an account the last time, and where it went.
    pub fn last_target(&self, username: &str) -> Option<(f64, Destination)> {
        let targets = self.targets.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        targets.get(username).map(|(time, target, _)| (*time, target.clone()))
    }

    /// Starts one account after the other. `action` begins the summary, for example "Joined".
    pub fn launch_all(&self, task: &str, action: &str, usernames: &[String], target: &Destination) -> Outcome {
        self.launch_for(None, task, action, usernames, target)
    }

    /// Like [`Self::launch_all`], for a preset of the schedule when it has a name.
    pub fn launch_for(
        &self,
        preset: Option<&str>,
        task: &str,
        action: &str,
        usernames: &[String],
        target: &Destination,
    ) -> Outcome {
        let by = preset.map_or(By::User, By::Schedule);
        let usernames = self.order(usernames);
        let mut failures: Vec<(&String, Failure)> = Vec::new();
        let mut worked = 0;
        let delay = launch_delay(&self.settings);
        let batch = StopGuard::default();
        if usernames.len() > 1 {
            self.batches().push(batch.0.clone());
        }
        for (index, username) in usernames.iter().enumerate() {
            match self.start(username, target, by) {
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
        let job_id = smallest_server(place_id, 1, &[])?;
        let target = Destination { place_id: place_id.into(), job_id, ..Destination::default() };
        self.launch_all("join_small_server", "Joined", usernames, &target)
    }

    /// Joins one public server that has room for all accounts.
    pub fn join_same_server(&self, usernames: &[String], place_id: &str) -> Outcome {
        say!("[INFO] join_same_server: {} accounts -> place {place_id}", usernames.len());
        let job_id = smallest_server(place_id, usernames.len() as i64, &[])?;
        let target = Destination { place_id: place_id.into(), job_id, ..Destination::default() };
        self.launch_all("join_same_server", "Joined", usernames, &target)
    }

    /// Begins to look for the server with the lowest ping. Nothing while another search runs.
    pub fn search(self: &Arc<Self>) -> Option<Search> {
        let searching = Searching::new(self.clone())?;
        // "Stop Launching" also ends the search.
        Some(Search { stop: self.begin(), searching })
    }

    pub fn is_searching(&self) -> bool {
        self.searching.load(Ordering::Acquire)
    }

    /// Finds a server with a low ping and room for all accounts. Nothing when it was stopped.
    pub fn nearest_server(
        &self,
        usernames: &[String],
        place_id: &str,
        without: &[String],
        stop: &Stop,
    ) -> Outcome<Option<String>> {
        say!("[INFO] join_nearest_server: {} accounts -> place {place_id}", usernames.len());
        let accounts = usernames.iter().filter_map(|name| self.store.get(name));
        let Some(cookie) = accounts.map(|account| account.cookie).find(|cookie| !cookie.is_empty()) else {
            let text = "None of the accounts has a cookie. Roblox only tells accounts where its servers are.";
            return Err(Failure::new("COOKIE_MISSING", "Account Cookie Missing", text));
        };
        let room = usernames.len() as i64;
        nearest::find(&self.settings, &self.pings, place_id, &cookie, room, without, stop)
    }
}

/// One search for the lowest ping runs at a time, and the button that joins says so.
pub(super) struct Searching(Arc<LaunchService>);

impl Searching {
    pub(super) fn new(service: Arc<LaunchService>) -> Option<Self> {
        (!service.searching.swap(true, Ordering::AcqRel)).then(|| Self(service))
    }
}

impl Drop for Searching {
    fn drop(&mut self) {
        self.0.searching.store(false, Ordering::Release);
    }
}

/// A search for the server with the lowest ping. It has ended when this is dropped.
pub struct Search {
    searching: Searching,
    stop: StopGuard,
}

impl Search {
    /// Finds a server with room for all accounts. Nothing when the user has stopped it.
    pub fn run(self, usernames: &[String], place_id: &str) -> Outcome<Option<Destination>> {
        let found = self.searching.0.nearest_server(usernames, place_id, &[], &self.stop.0)?;
        Ok(found.map(|job_id| Destination { place_id: place_id.into(), job_id, ..Destination::default() }))
    }
}

/// The public server with the fewest players that has room for `room` more and is not in `without`.
pub(super) fn smallest_server(place_id: &str, room: i64, without: &[String]) -> Outcome<String> {
    let mut servers = servers::emptiest(place_id)?;
    servers.retain(|server| server.has_room_for(room) && !without.contains(&server.job_id));
    let Some(server) = servers.into_iter().min_by_key(|server| server.playing) else {
        say!("[WARNING] join_small_server: No joinable servers found for place {place_id}");
        let text = if room > 1 {
            format!("No public server of this game has room for {room} accounts.")
        } else {
            "No joinable public server was found for this game.".into()
        };
        return Err(Failure::new("NO_JOINABLE_SERVER", "No Available Server", text).retryable());
    };
    let players = format!("{}/{} players", server.playing, server.most);
    say!("[INFO] join_small_server: Joining server {} ({players})", server.job_id);
    Ok(server.job_id)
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
    fn the_schedule_knows_its_own_launches() {
        let folder = tempfile::tempdir().unwrap();
        let world = crate::platform::fake::World::new(folder.path());
        world.install_roblox(100);
        let service = service(folder.path());
        for name in ["A", "B"] {
            let record = serde_json::json!({"cookie": name, "user_id": if name == "A" { 11 } else { 22 }});
            service.store.insert(name, record.as_object().unwrap().clone(), false).unwrap();
        }
        set(|request| {
            let has_token = request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("x-csrf-token"));
            let (status, name) = if has_token { (200, "rbx-authentication-ticket") } else { (403, "x-csrf-token") };
            crate::net::testing::reply_with(status, name, "T")
        });
        let game = Destination { place_id: "1".into(), ..Destination::default() };
        let number = |name: &str| service.targets.lock().unwrap()[name].2.clone();
        service.launch_for(Some("Night"), "join", "Joined", &names(&["A", "B"]), &game).unwrap();
        // Auto-Rejoin goes on with the session of the schedule. What the user starts afterwards is another one.
        service.launch("A", &game).unwrap();
        let (rejoined, first) = (number("A"), number("B"));
        service.launch_all("join", "Joined", &names(&["B"]), &game).unwrap();
        service.launch("B", &game).unwrap();
        let mut ended = service.end_scheduled("Night");
        ended.sort_by(|(a, ..), (b, ..)| a.cmp(b));
        let ended: Vec<_> = ended.iter().map(|(name, launch, last)| (name.as_str(), &launch.tracker, *last)).collect();
        assert_eq!(ended, [("A", &rejoined, true), ("B", &first, false)]);
        assert!(service.end_scheduled("Night").is_empty());
    }

    #[test]
    fn one_search_runs_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let service = Arc::new(service(folder.path()));
        let search = service.search().unwrap();
        assert!(service.is_searching() && service.is_busy() && service.search().is_none());
        assert_eq!(search.run(&names(&["A"]), "1").unwrap_err().code, "COOKIE_MISSING");
        assert!(!service.is_searching() && !service.is_busy());
        let record = serde_json::json!({"cookie": "c"});
        service.store.insert("A", record.as_object().unwrap().clone(), false).unwrap();
        let search = service.search().unwrap();
        service.stop_batches();
        set(|_| reply(200, r#"{"data":[{"id":"a","playing":1,"maxPlayers":9}]}"#));
        assert_eq!(search.run(&names(&["A"]), "1").unwrap(), None);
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
        assert_eq!(smallest_server("1", 1, &[]).unwrap(), "a");
        assert_eq!(smallest_server("1", 7, &[]).unwrap(), "a");
        assert_eq!(smallest_server("1", 1, &["a".into()]).unwrap(), "b");
        let failure = smallest_server("1", 8, &[]).unwrap_err();
        assert_eq!((failure.code.as_str(), failure.message.contains("8 accounts")), ("NO_JOINABLE_SERVER", true));
        set(|_| reply(200, r#"{"data":[]}"#));
        assert_eq!(smallest_server("1", 1, &[]).unwrap_err().code, "NO_JOINABLE_SERVER");
        set(|_| reply(429, ""));
        assert_eq!(smallest_server("1", 1, &[]).unwrap_err().code, "SERVER_LIST_LIMITED");
        assert_eq!(smallest_server("x&y", 1, &[]).unwrap_err().code, "PLACE_ID_INVALID");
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
