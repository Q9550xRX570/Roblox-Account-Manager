//! Running Roblox clients and the accounts they belong to.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use chrono::NaiveDateTime;
use regex_lite::Regex;

use crate::accounts::store::AccountStore;
use crate::core::paths;
use crate::platform::process::{self, CLIENT, Identity, Running};

/// How old an answer of [`recent`] can be. Every test has its own clients.
const FRESH: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 400 });
/// A client writes its log file soon after the start.
const LOG_DELAY: i64 = 60;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The clients that run right now, oldest first.
pub fn running() -> Vec<Running> {
    /// Whether the program file is really from Roblox, by client.
    static CHECKED: Mutex<Option<HashMap<Identity, bool>>> = Mutex::new(None);
    let mut clients = process::processes(&[CLIENT]);
    let mut checked = lock(&CHECKED);
    let known = checked.take().unwrap_or_default();
    let mut current = HashMap::new();
    clients.retain(|client| {
        let valid = known.get(&client.identity).copied().unwrap_or_else(|| {
            let description = process::description(client.identity.pid).unwrap_or_default();
            description.is_empty() || description.to_lowercase().contains("roblox")
        });
        current.insert(client.identity, valid);
        valid
    });
    *checked = Some(current);
    clients.sort_by_key(|client| (client.identity.created, client.identity.pid));
    clients
}

/// Like [`running`] for work that repeats, several parts of the program share one answer.
pub fn recent() -> Vec<Running> {
    static LAST: Mutex<Option<(Instant, Vec<Running>)>> = Mutex::new(None);
    let mut last = lock(&LAST);
    if let Some((time, clients)) = last.as_ref()
        && time.elapsed() < FRESH
    {
        return clients.clone();
    }
    let clients = running();
    *last = Some((Instant::now(), clients.clone()));
    clients
}

pub fn is_running(client: Identity) -> bool {
    running().iter().any(|running| running.identity == client)
}

/// The web page encodes the sign in front of the number, as `%3A` or `%3D`.
static TRACKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)browsertrackerid(?:%3[ad]|[^0-9]){0,32}(\d+)").expect("a valid pattern"));
/// The time in the name of a log.
static STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d{8}T\d{6}Z").expect("a valid pattern"));

/// The number in the command line that tells which launch started the client.
pub fn tracker(pid: u32) -> Option<String> {
    let line = process::command_line(pid)?;
    let numbers: HashSet<String> = TRACKER.captures_iter(&line).map(|found| found[1].to_owned()).collect();
    if numbers.len() == 1 { numbers.into_iter().next() } else { None }
}

/// What the log file of a client tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log {
    pub path: PathBuf,
    /// When the client was started, in seconds since 1970.
    pub time: i64,
    pub user_id: String,
    pub tracker: Option<String>,
}

fn logs_folder() -> PathBuf {
    #[cfg(test)]
    if let Some(folder) = crate::platform::fake::logs() {
        return folder;
    }
    paths::local_app_data().join("Roblox").join("logs")
}

/// The time in a name like `0.650.1_20241119T110101Z_Player_12345_last.log`.
fn log_time(name: &str) -> Option<i64> {
    let stamp = STAMP.find(name)?;
    let time = NaiveDateTime::parse_from_str(stamp.as_str(), "%Y%m%dT%H%M%SZ").ok()?;
    Some(time.and_utc().timestamp())
}

/// Reads who plays from the beginning of a log.
fn read_log(path: &Path, time: i64) -> Option<Log> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(50_000).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lower = text.to_ascii_lowercase();
    let user_id = lower.split_once("userid:")?.1.split(',').next()?.trim();
    if user_id.is_empty() || !user_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let tracker = TRACKER.captures(&text).map(|found| found[1].to_owned());
    Some(Log { path: path.to_owned(), time, user_id: user_id.to_owned(), tracker })
}

/// The logs that name a user, of clients that were started in a period.
pub fn logs(from: i64, to: i64) -> Vec<Log> {
    type Known = HashMap<PathBuf, (Option<SystemTime>, u64, Option<Log>)>;
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let mut known = lock(&KNOWN);
    let known = known.get_or_insert_default();
    let mut present = HashSet::new();
    let mut found = Vec::new();
    for entry in fs::read_dir(logs_folder()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(time) = name.ends_with("_last.log").then(|| log_time(&name)).flatten() else { continue };
        let path = entry.path();
        present.insert(path.clone());
        if !(from..=to).contains(&time) {
            continue;
        }
        let Ok(data) = fs::metadata(&path) else { continue };
        let (changed, size) = (data.modified().ok(), data.len());
        let log = match known.get(&path) {
            Some((known_change, known_size, log)) if (*known_change, *known_size) == (changed, size) => log.clone(),
            _ => {
                let log = read_log(&path, time);
                known.insert(path, (changed, size, log.clone()));
                log
            }
        };
        found.extend(log);
    }
    known.retain(|path, _| present.contains(path));
    found.sort_by(|a, b| (a.time, &a.path).cmp(&(b.time, &b.path)));
    found
}

/// The log of a client, by its number or because the client has it open.
pub fn log_of(client: Identity) -> Option<PathBuf> {
    let (start, tracker) = (client.started().floor() as i64, tracker(client.pid));
    let logs = logs(start, start + LOG_DELAY);
    let numbered = logs.iter().find(|log| tracker.is_some() && log.tracker == tracker);
    let found = numbered.or_else(|| logs.iter().find(|log| process::file_users(&log.path).contains(&client.pid)));
    found.map(|log| log.path.clone())
}

/// How sure it is that a user plays in a client, the best last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Evidence {
    /// Its log is the next one that was started, but there are others that could be it.
    Guess,
    /// There is only one log that was started at this time.
    Time,
    /// The client has the log open.
    OpenLog,
    /// The log names the same launch as the client.
    Tracker,
    /// This program started the client.
    Launch,
}

impl Evidence {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Guess | Self::Time => "single timestamp match",
            Self::OpenLog => "exact open log file",
            Self::Tracker => "browser tracker ID",
            Self::Launch => "recorded launch tracker ID",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub user_id: String,
    pub evidence: Evidence,
    log: Option<PathBuf>,
}

impl Owner {
    /// Whether the client can be closed or hidden because of this. The time of a log is only enough when no other log
    /// can follow any more, the one of this client can be late.
    pub fn is_sure(&self, client: Identity) -> bool {
        self.evidence >= Evidence::OpenLog || self.evidence == Evidence::Time && !can_get_log(client)
    }
}

/// Whether a client is so young that its log may still be missing.
fn can_get_log(client: Identity) -> bool {
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1e3;
    (0.0..=LOG_DELAY as f64).contains(&(now - client.started()))
}

/// Remembers which user plays in which client.
pub struct Owners {
    store: Arc<AccountStore>,
    known: Mutex<HashMap<Identity, Owner>>,
}

impl Owners {
    pub fn new(store: Arc<AccountStore>) -> Self {
        Self { store, known: Mutex::default() }
    }

    /// The user IDs of running clients. Clients that have not written a log yet are missing.
    pub fn of(&self, clients: &[Running]) -> HashMap<u32, String> {
        let found = self.known(clients).into_iter();
        found.map(|(identity, owner)| (identity.pid, owner.user_id)).collect()
    }

    /// Like [`Self::of`], with how sure each answer is.
    pub fn known(&self, clients: &[Running]) -> HashMap<Identity, Owner> {
        let mut known = lock(&self.known);
        known.retain(|identity, _| clients.iter().any(|client| client.identity == *identity));
        let open = |owner: Option<&Owner>| owner.is_none_or(|owner| owner.evidence < Evidence::OpenLog);
        let unsure: Vec<Identity> =
            clients.iter().map(|client| client.identity).filter(|identity| open(known.get(identity))).collect();
        if unsure.is_empty() {
            return known.clone();
        }

        // Clients this program started are known by the number they were started with.
        let launches = self.store.launches();
        let mut searching = Vec::new();
        for identity in unsure {
            let tracker = tracker(identity.pid);
            let launch = launches.iter().find(|(number, _)| tracker.as_ref() == Some(number));
            if let Some((_, launch)) = launch {
                let user_id = launch.user_id.clone();
                known.insert(identity, Owner { user_id, evidence: Evidence::Launch, log: None });
            } else {
                searching.push((identity, tracker));
            }
        }

        // The others tell it in their logs. The surest way goes first for all of them, so
        // nobody guesses a log that belongs to another client.
        for way in [Evidence::Tracker, Evidence::OpenLog, Evidence::Time] {
            let left = searching.iter().filter(|(identity, _)| open(known.get(identity))).count();
            // With several clients the time alone proves nothing.
            let way = if way == Evidence::Time && left > 1 { Evidence::Guess } else { way };
            for (identity, tracker) in &searching {
                if open(known.get(identity)) {
                    let owner = by_log(*identity, tracker.as_deref(), &known, way);
                    if let Some(owner) = owner {
                        // Who only guessed this log has to look again.
                        known.retain(|_, other| other.log != owner.log || other.log.is_none());
                        known.insert(*identity, owner);
                    }
                }
            }
        }
        known.clone()
    }

    /// The running clients that surely belong to a user, oldest first.
    pub fn clients_of(&self, user_id: &str) -> Vec<Identity> {
        let clients = running();
        let owners = self.known(&clients);
        let own = clients.iter().map(|client| client.identity);
        own.filter(|client| owners.get(client).is_some_and(|owner| owner.user_id == user_id && owner.is_sure(*client)))
            .collect()
    }

    /// Whether a new client looks like the one of a user, which will be sure in a moment.
    pub fn is_guessing(&self, user_id: &str) -> bool {
        let owners = self.known(&running());
        owners.iter().any(|(client, owner)| owner.user_id == user_id && !owner.is_sure(*client) && can_get_log(*client))
    }
}

/// Looks for the log of a client in one way.
fn by_log(client: Identity, tracker: Option<&str>, known: &HashMap<Identity, Owner>, way: Evidence) -> Option<Owner> {
    // The time in the name has no fractions.
    let start = client.started().floor() as i64;
    let mut logs = logs(start, start + LOG_DELAY);
    let guessing = way < Evidence::OpenLog;
    logs.retain(|log| {
        let mut others = known.iter().filter(|(other, _)| **other != client);
        others.all(|(_, owner)| {
            let same_log = owner.log.as_ref() == Some(&log.path);
            // Clients that were started here are known without their log.
            let its_log = owner.log.is_none() && guessing && owner.user_id == log.user_id;
            !its_log && (!same_log || !guessing && owner.evidence < Evidence::OpenLog)
        })
    });
    let mut evidence = way;
    let log = match way {
        Evidence::Tracker => logs.into_iter().find(|log| tracker.is_some() && log.tracker.as_deref() == tracker),
        Evidence::OpenLog => logs.into_iter().find(|log| process::file_users(&log.path).contains(&client.pid)),
        _ => {
            // A log with another number belongs to another client.
            logs.retain(|log| tracker.is_none() || log.tracker.is_none());
            if logs.len() > 1 {
                evidence = Evidence::Guess;
            }
            logs.into_iter().next()
        }
    }?;
    Some(Owner { user_id: log.user_id, evidence, log: Some(log.path) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::fake;
    use crate::accounts::store::testing::store;

    #[test]
    fn owners_are_found_by_launch_and_by_log() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let owners = Owners::new(store(folder.path()));
        owners.store.record_launch("A", "A", "777", 1000.0);
        world.start(1, 1000.2, "RobloxPlayerBeta.exe roblox-player:1+browsertrackerid:777+x");
        world.start(2, 1001.5, "RobloxPlayerBeta.exe roblox-player:1+browsertrackerid:888+x");
        world.start(3, 1002.0, "RobloxPlayerBeta.exe");
        // The second client has the slowest log, its number tells the logs apart.
        world.log(1001, "a", "[time] BrowserTrackerId: 777 joined userid: 11, x");
        world.log(1003, "c", "userid:33, name");
        let clients = running();
        assert_eq!(owners.of(&clients), HashMap::from([(1, "11".into()), (2, "33".into())]));
        world.log(1004, "b", "browserTrackerId=888 UserId: 22, x");
        // An answer stays the same as long as the client runs.
        assert_eq!(owners.of(&clients).len(), 3);
        assert_eq!(owners.clients_of("11"), [clients[0].identity]);
        world.end(1);
        assert_eq!(owners.of(&running()).len(), 2);
    }

    #[test]
    fn open_logs_are_better_than_the_time() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let owners = Owners::new(store(folder.path()));
        let first = world.start(1, 1000.0, "").to_owned();
        let second = world.start(2, 1001.0, "");
        world.log(1002, "b", "userid:22,");
        world.log(1003, "a", "userid:11,");
        let evidence = |owners: &Owners, client| owners.known(&running())[&client].evidence;
        assert_eq!(evidence(&owners, first), Evidence::Guess);
        assert_eq!(evidence(&owners, second), Evidence::Guess);
        // A guess is corrected as soon as something better is known.
        world.keep_open(1, "a");
        world.keep_open(2, "b");
        assert_eq!(owners.of(&running()), HashMap::from([(1, "11".into()), (2, "22".into())]));
        assert_eq!(evidence(&owners, first), Evidence::OpenLog);
        // The time is enough when only one client and one log are left.
        let third = world.start(3, 1010.0, "");
        world.log(1012, "c", "userid:33,");
        assert_eq!(evidence(&owners, third), Evidence::Time);
        assert_eq!(owners.clients_of("33"), [third]);
    }

    #[test]
    fn a_guess_does_not_make_a_client_own() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let owners = Owners::new(store(folder.path()));
        let now = chrono::Utc::now().timestamp();
        // The log of a client that has ended already, the one of the new client is not there yet.
        let client = world.start(1, now as f64 - 2.0, "");
        world.log(now - 1, "a", "userid:11,");
        assert_eq!(owners.of(&running())[&1], "11");
        assert!(owners.clients_of("11").is_empty() && owners.is_guessing("11") && !owners.is_guessing("22"));
        world.log(now, "b", "userid:22,");
        world.keep_open(1, "b");
        assert_eq!(owners.clients_of("22"), [client]);
        assert!(!owners.is_guessing("11") && !owners.is_guessing("22"));
    }

    #[test]
    fn trackers_and_logs_are_read() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        world.start(5, 10.0, "x browserTrackerId%3D42%26y browsertrackerid:42");
        world.start(6, 10.0, "browsertrackerid:1 browsertrackerid:2");
        assert_eq!((tracker(5).as_deref(), tracker(6)), (Some("42"), None));
        world.log(100, "old", "userid:9,");
        world.log(500, "none", "nothing here");
        world.log(501, "bad", "userid:abc,");
        assert_eq!(logs(0, 1000).len(), 1);
        world.log(500, "none", "now there is one: UserID: 8 , x");
        let found = logs(400, 600);
        assert_eq!((found.len(), found[0].user_id.as_str(), found[0].time), (1, "8", 500));
        assert_eq!(log_time("0.650.1_20241119T110101Z_Player_12345_last.log"), Some(1_732_014_061));
    }

    #[test]
    fn programs_of_others_with_the_same_name_are_ignored() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        world.start(1, 10.0, "");
        world.start(2, 11.0, "");
        world.describe(1, "Something else");
        world.describe(2, "Roblox Game Client");
        assert_eq!(running().iter().map(|client| client.identity.pid).collect::<Vec<_>>(), [2]);
    }
}
