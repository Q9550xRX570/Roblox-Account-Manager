//! Starts Roblox again when an account is no longer in its game.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::clients::{self, Owners};
use super::launching::LaunchService;
use super::notices::Notice;
use crate::accounts::encryption::random_bytes;
use crate::accounts::store::AccountStore;
use crate::core::file::Stored;
use crate::core::json::{integer, truthy};
use crate::core::{Settings, Stop};
use crate::net::Request;
use crate::platform::process::{Identity, kill_process};
use crate::roblox::api::{self, Presence, Unanswered};
use crate::roblox::launch::Destination;
use crate::say;

/// Pages that answer whenever the internet works.
const TEST_PAGES: [&str; 2] =
    ["https://www.google.com/generate_204", "https://www.cloudflare.com/cdn-cgi/trace"];

/// After so many checks without an answer the user is told.
const SILENT_CHECKS: u32 = 3;

/// So many seconds a client has for the way into its game. Roblox shows the game only at the end of it, and next to
/// other clients that can take long.
const LOADING: f64 = 90.0;

/// How an account is watched.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Follows a user instead of joining a place.
    pub join_user: bool,
    pub target_user: String,
    pub place_id: String,
    pub private_server: String,
    pub job_id: String,
    /// Seconds between two checks.
    pub check_interval: i64,
    pub max_retries: i64,
    /// Asks Roblox, otherwise only the program has to run.
    pub check_presence: bool,
    /// Also compares the game.
    pub check_place_id: bool,
    pub check_internet: bool,
    /// Stops after many launches in a short time.
    pub temp_lock: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            join_user: false,
            target_user: String::new(),
            place_id: String::new(),
            private_server: String::new(),
            job_id: String::new(),
            check_interval: 10,
            max_retries: 5,
            check_presence: true,
            check_place_id: true,
            check_internet: false,
            temp_lock: false,
        }
    }
}

impl Config {
    fn from_json(data: &Value) -> Self {
        let text = |key: &str| match &data[key] {
            Value::String(text) => text.trim().to_owned(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        };
        let number = |key: &str, default| data.get(key).and_then(integer).unwrap_or(default);
        let flag = |key: &str, default| data.get(key).map_or(default, truthy);
        Self {
            join_user: data["join_mode"] == "user",
            target_user: text("target_user"),
            place_id: text("place_id"),
            private_server: text("private_server"),
            job_id: text("job_id"),
            check_interval: number("check_interval", 10),
            max_retries: number("max_retries", 5),
            check_presence: flag("check_presence", true),
            check_place_id: flag("check_place_id", true),
            check_internet: flag("check_internet", false),
            temp_lock: flag("temp_lock_enabled", false),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "join_mode": if self.join_user { "user" } else { "place" },
            "target_user": self.target_user,
            "place_id": self.place_id,
            "private_server": self.private_server,
            "job_id": self.job_id,
            "check_interval": self.check_interval,
            "max_retries": self.max_retries,
            "check_presence": self.check_presence,
            "check_place_id": self.check_place_id,
            "check_internet": self.check_internet,
            "temp_lock_enabled": self.temp_lock,
        })
    }

    fn label(&self) -> String {
        if self.join_user { format!("User {}", self.target_user) } else { format!("Place {}", self.place_id) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Inactive,
    Active,
    Waiting,
    Launching,
}

/// What an account does right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub state: State,
    pub detail: String,
}

/// The thread that watches one account.
struct Worker {
    account: String,
    config: Config,
    stop: Stop,
    alive: AtomicBool,
    status: Mutex<String>,
}

/// When Roblox may be asked again.
#[derive(Default)]
struct Turn {
    next: Option<Instant>,
    /// How often in a row there were too many requests.
    refusals: u32,
}

pub struct AutoRejoin {
    store: Arc<AccountStore>,
    settings: Settings,
    launcher: Arc<LaunchService>,
    owners: Arc<Owners>,
    configs: Stored<Map<String, Value>>,
    workers: Mutex<HashMap<String, Arc<Worker>>>,
    /// One client starts after the other, so a new one can be told apart.
    launching: Mutex<()>,
    /// Shared by all accounts, Roblox counts their requests together.
    turn: Mutex<Turn>,
    internet: Mutex<Option<(Instant, bool)>>,
    /// When accounts have joined again, for example `14:05`.
    rejoins: Mutex<HashMap<String, String>>,
    /// Called when a status changes.
    changed: Box<dyn Fn() + Send + Sync>,
    /// Called when an account needs the user.
    pub alarm: Box<dyn Fn(Notice) + Send + Sync>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn random(low: f64, high: f64) -> f64 {
    low + (high - low) * (u64::from_le_bytes(random_bytes()) as f64 / u64::MAX as f64)
}

/// Tests do not have so much time.
fn seconds(value: f64) -> Duration {
    Duration::from_secs_f64(if cfg!(test) { value / 200.0 } else { value })
}

impl AutoRejoin {
    pub fn open(
        data_dir: &Path,
        store: Arc<AccountStore>,
        settings: Settings,
        launcher: Arc<LaunchService>,
        owners: Arc<Owners>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let configs = Stored::open(
            data_dir.join("auto_rejoin.json"),
            ".auto_rejoin.",
            |data| match data {
                Value::Object(configs) => Some(configs),
                _ => None,
            },
            |configs| Value::Object(configs.clone()),
        );
        Self {
            store,
            settings,
            launcher,
            owners,
            configs,
            workers: Mutex::default(),
            launching: Mutex::default(),
            turn: Mutex::default(),
            internet: Mutex::default(),
            rejoins: Mutex::default(),
            changed: Box::new(changed),
            alarm: Box::new(|_| {}),
        }
    }

    /// The watched accounts in the order they were added.
    pub fn configs(&self) -> Vec<(String, Config)> {
        let read = |(name, config): (&String, &Value)| (name.clone(), Config::from_json(config));
        self.configs.with(|configs| configs.iter().map(read).collect())
    }

    pub fn config(&self, account: &str) -> Option<Config> {
        self.configs.with(|configs| configs.get(account).map(Config::from_json))
    }

    /// Watches the accounts from now on. A running account keeps its old values until the next start.
    pub fn save(&self, accounts: &[String], config: &Config) -> io::Result<()> {
        self.change(|configs| {
            for account in accounts {
                configs.insert(account.clone(), config.to_json());
            }
        })
    }

    pub fn remove(&self, account: &str) -> io::Result<()> {
        self.stop(account);
        self.change(|configs| {
            configs.shift_remove(account);
        })
    }

    fn change(&self, change: impl FnOnce(&mut Map<String, Value>)) -> io::Result<()> {
        self.configs
            .change(change)
            .inspect_err(|error| say!("[ERROR] Auto-Rejoin configs could not be saved: {error}"))
    }

    pub fn status(&self, account: &str) -> Status {
        let workers = lock(&self.workers);
        let Some(worker) = workers.get(account) else {
            return Status { state: State::Inactive, detail: String::new() };
        };
        let detail = lock(&worker.status).clone();
        let state = if !worker.alive.load(Ordering::Acquire) {
            State::Inactive
        } else if detail.starts_with("Waiting:") {
            State::Waiting
        } else if detail.starts_with("Launching") || detail.starts_with("Rejoining") {
            State::Launching
        } else {
            State::Active
        };
        Status { state, detail }
    }

    /// When an account has joined again the last time.
    pub fn last_rejoin(&self, account: &str) -> Option<String> {
        lock(&self.rejoins).get(account).cloned()
    }

    /// Does nothing for accounts that are watched already or not set up.
    pub fn start(self: &Arc<Self>, account: &str) {
        let Some(config) = self.config(account) else { return };
        let mut workers = lock(&self.workers);
        if workers.get(account).is_some_and(|worker| worker.alive.load(Ordering::Acquire)) {
            return;
        }
        let worker = Arc::new(Worker {
            account: account.to_owned(),
            config,
            stop: Stop::new(),
            alive: AtomicBool::new(true),
            status: Mutex::new("Launching...".into()),
        });
        let (service, own) = (self.clone(), worker.clone());
        let work = move || {
            let _ = Run::new(&service, &own).follow();
            own.alive.store(false, Ordering::Release);
            say!("[Auto-Rejoin] [{}] Worker stopped.", own.account);
            (service.changed)();
        };
        match thread::Builder::new().name(format!("rejoin {account}")).spawn(work) {
            Ok(_) => {
                workers.insert(account.to_owned(), worker);
            }
            Err(error) => say!("[ERROR] Auto-Rejoin could not start for {account}: {error}"),
        }
    }

    pub fn start_all(self: &Arc<Self>) {
        for (account, _) in self.configs() {
            self.start(&account);
        }
    }

    pub fn stop(&self, account: &str) {
        if let Some(worker) = lock(&self.workers).remove(account) {
            worker.stop.stop();
        }
    }

    pub fn stop_all(&self) {
        for (_, worker) in lock(&self.workers).drain() {
            worker.stop.stop();
        }
    }

    /// Leaves Roblox alone after too many requests, longer every time.
    fn note_answer(&self, limited: Option<Option<Duration>>) {
        let mut turn = lock(&self.turn);
        let Some(asked) = limited else {
            turn.refusals = 0;
            return;
        };
        let usual = Duration::from_secs(10 << turn.refusals.min(5));
        let wait = asked.unwrap_or(usual).clamp(Duration::from_secs(5), Duration::from_secs(300));
        turn.refusals += 1;
        turn.next = Some(Instant::now() + seconds(wait.as_secs_f64()));
        say!("[Auto-Rejoin] Roblox is limiting the checks, the next one is in {}s.", wait.as_secs());
    }

    /// The answer is used for ten seconds by all accounts.
    fn has_internet(&self) -> bool {
        let mut last = lock(&self.internet);
        if let Some((time, answer)) = *last
            && time.elapsed() < seconds(10.0)
        {
            return answer;
        }
        let answer = connectivity_pages(&self.settings)
            .iter()
            .any(|page| Request::get(page).timeout(3).send().is_ok_and(|reply| reply.status < 500));
        *last = Some((Instant::now(), answer));
        answer
    }
}

/// The pages from the settings, or the usual ones without valid entries.
pub fn connectivity_pages(settings: &Settings) -> Vec<String> {
    let own = settings.get("connectivity_check_urls");
    let own = own.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let is_link = |link: &&str| {
        let address = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://"));
        address.is_some_and(|address| address.starts_with(|letter: char| letter.is_ascii_alphanumeric() || letter == '['))
    };
    let own: Vec<String> = own.map(str::trim).filter(is_link).map(str::to_owned).collect();
    if own.is_empty() { TEST_PAGES.map(str::to_owned).to_vec() } else { own }
}

/// The worker was stopped or cannot go on.
struct End;

enum Check {
    /// Or still on the way.
    InGame,
    /// `server` is where the account is instead.
    Gone { server: String },
    Unknown(Unanswered),
}

/// What the thread of a worker knows.
struct Run<'a> {
    service: &'a AutoRejoin,
    worker: &'a Worker,
    user_id: String,
    cookie: String,
    /// Clients of the account, the newest one last.
    clients: Vec<Identity>,
    /// The user to follow.
    target_id: Option<u64>,
    launches: VecDeque<Instant>,
}

impl<'a> Run<'a> {
    fn new(service: &'a AutoRejoin, worker: &'a Worker) -> Self {
        Self {
            service,
            worker,
            user_id: String::new(),
            cookie: String::new(),
            clients: Vec::new(),
            target_id: None,
            launches: VecDeque::new(),
        }
    }

    fn config(&self) -> &'a Config {
        &self.worker.config
    }

    fn status(&self, text: impl Into<String>) {
        *lock(&self.worker.status) = text.into();
        (self.service.changed)();
    }

    fn log(&self, text: impl std::fmt::Display) {
        say!("[Auto-Rejoin] [{}] {text}", self.worker.account);
    }

    fn fail<T>(&self, text: &str) -> Result<T, End> {
        self.status(text);
        let reason = text.split_once(": ").map_or(text, |(_, reason)| reason).replace("place_id", "Place ID");
        (self.service.alarm)(Notice::Stopped { account: self.worker.account.clone(), reason });
        Err(End)
    }

    fn wait(&self, time: f64) -> Result<(), End> {
        if self.worker.stop.wait(seconds(time)) { Err(End) } else { Ok(()) }
    }

    /// Waits until the next check, never exactly as long as other accounts do.
    fn pause(&self) -> Result<(), End> {
        let time = self.config().check_interval.max(3) as f64;
        self.wait(time + random(0.2, (time * 0.2).min(1.5)))
    }

    fn can_launch(&self) -> bool {
        !self.config().check_internet || self.service.has_internet()
    }

    /// Launches that failed without internet do not count. Returns whether there was none.
    fn wait_for_internet(&self) -> Result<bool, End> {
        let mut waited = false;
        while !self.service.has_internet() {
            if !waited {
                self.log("No internet connection, trying again when it is back.");
                self.status("Waiting: no internet connection");
            }
            waited = true;
            self.pause()?;
        }
        Ok(waited)
    }

    fn follow(&mut self) -> Result<(), End> {
        let config = self.config();
        self.check_config()?;
        self.wait(random(4.0, 8.0))?;

        let active = format!("ACTIVE - {}", config.label());
        let mut target = self.first_client()?;
        self.status(&active);

        let (mut retries, mut misses, mut unknown) = (0, 0, 0);
        loop {
            let server = match self.check(&target)? {
                Check::InGame => {
                    if unknown >= SILENT_CHECKS {
                        self.status(&active);
                    }
                    (retries, misses, unknown) = (0, 0, 0);
                    self.pause()?;
                    continue;
                }
                Check::Unknown(problem) => {
                    misses = 0;
                    if problem == Unanswered::SignedOut && self.wait_for_sign_in()? {
                        unknown = 0;
                        self.status(&active);
                        continue;
                    }
                    unknown += 1;
                    if unknown == SILENT_CHECKS {
                        let text = match problem {
                            Unanswered::Limited(_) => "Roblox is limiting the checks",
                            _ => "no answer from Roblox, check your internet",
                        };
                        self.log(format!("The game cannot be checked: {text}."));
                        self.status(format!("Waiting: {text}"));
                    }
                    self.pause()?;
                    continue;
                }
                Check::Gone { server } => server,
            };
            unknown = 0;
            // Roblox can need longer to start than a launch waits, and the user can be faster than the next one.
            if !self.is_running() && self.adopt()? {
                misses = 0;
                continue;
            }
            // While a game moves the account to another server, one check can fail.
            misses += 1;
            if misses < 2 {
                self.pause()?;
                continue;
            }
            // Roblox hides the game from a refused cookie, so the client may be where it should be.
            if self.wait_for_sign_in()? {
                (retries, misses) = (0, 0);
                self.status(&active);
                continue;
            }
            if config.join_user && !self.can_launch() {
                self.status("Waiting: no internet connection");
                self.pause()?;
                continue;
            }
            let Some(next) = self.destination(server)? else {
                self.pause()?;
                continue;
            };
            // The user sends the account somewhere right now, its next client is followed.
            if self.service.launcher.is_held(&self.worker.account) {
                misses = 0;
                self.pause()?;
                continue;
            }
            retries += 1;
            misses = 0;
            let count = format!("{retries}/{}", config.max_retries);
            self.log(format!("Disconnect detected, attempt {count}"));
            self.status(format!("Rejoining... ({count})"));
            if !self.close_clients()? {
                self.status("Rejoin delayed: closing old client");
                self.pause()?;
                continue;
            }
            while !self.can_launch() {
                self.pause()?;
            }
            if self.adopt()? || self.launch(&next)? {
                target = next;
                self.log("Rejoin successful");
                let time = chrono::Local::now().format("%H:%M").to_string();
                lock(&self.service.rejoins).insert(self.worker.account.clone(), time);
                retries = 0;
                self.status(&active);
                self.wait(10.0)?;
                continue;
            }
            self.status(format!("Launch failed ({count})"));
            if retries >= config.max_retries && self.wait_for_internet()? {
                retries = 0;
                continue;
            }
            if retries >= config.max_retries {
                self.log("Max retries reached, stopping.");
                return self.fail("STOPPED: max retries reached");
            }
            self.pause()?;
        }
    }

    fn check_config(&mut self) -> Result<(), End> {
        let config = self.config();
        if config.join_user && (config.target_user.is_empty() || config.target_user.parse() == Ok(0)) {
            return self.fail("ERROR: no target user");
        }
        if !config.join_user && config.place_id.is_empty() {
            return self.fail("ERROR: no place_id");
        }
        let name = &self.worker.account;
        let Some(account) = self.service.store.get(name) else {
            return self.fail("ERROR: account not found");
        };
        if config.join_user && account.cookie.is_empty() {
            return self.fail("ERROR: account cookie is missing");
        }
        self.cookie = account.cookie;
        self.user_id = account.user_id;
        if self.user_id.is_empty() {
            let Some(id) = api::user_id_of(name) else {
                return self.fail("ERROR: cannot resolve user ID");
            };
            let _ = self.service.store.change(|accounts| {
                let record = accounts.get_mut(name).and_then(Value::as_object_mut);
                record.map(|record| record.insert("user_id".into(), id.into()));
            });
            self.user_id = id.to_string();
        }
        Ok(())
    }

    /// Finds the client of the account or starts one. Returns where it is.
    fn first_client(&mut self) -> Result<Destination, End> {
        let config = self.config();
        let mut retries = 0;
        loop {
            if config.join_user && !self.can_launch() {
                self.status("Waiting: no internet connection");
                self.pause()?;
                continue;
            }
            let Some(target) = self.destination(String::new())? else {
                self.pause()?;
                continue;
            };
            if self.adopt()? {
                return Ok(target);
            }
            if self.service.launcher.is_held(&self.worker.account) {
                self.pause()?;
                continue;
            }
            self.status(format!("Launching... ({})", config.label()));
            while !self.can_launch() {
                self.pause()?;
            }
            if self.launch(&target)? {
                return Ok(target);
            }
            if self.wait_for_sign_in()? {
                retries = 0;
                continue;
            }
            retries += 1;
            self.status(format!("Launch failed ({retries}/{})", config.max_retries));
            if retries >= config.max_retries && self.wait_for_internet()? {
                retries = 0;
                continue;
            }
            if retries >= config.max_retries {
                return self.fail("STOPPED: max retries");
            }
            self.pause()?;
        }
    }

    /// All accounts together ask at most every 0.4 seconds. Returns whether Roblox can be asked,
    /// it cannot while it wants to be left alone.
    fn take_turn(&self) -> Result<bool, End> {
        loop {
            let mut turn = lock(&self.service.turn);
            let now = Instant::now();
            let wait = turn.next.map_or(Duration::ZERO, |next| next.saturating_duration_since(now));
            if wait.is_zero() {
                turn.next = Some(now + seconds(0.4));
                return Ok(true);
            }
            if turn.refusals > 0 {
                return Ok(false);
            }
            drop(turn);
            if self.worker.stop.wait(wait) {
                return Err(End);
            }
        }
    }

    /// The user can sign in again while the account is watched, the old cookie does not work any more then.
    fn newest_cookie(&self) -> String {
        let account = self.service.store.get(&self.worker.account);
        let cookie = account.map(|account| account.cookie).filter(|cookie| !cookie.is_empty());
        cookie.unwrap_or_else(|| self.cookie.clone())
    }

    fn presence(&self, user_id: u64) -> Result<Result<Presence, Unanswered>, End> {
        if !self.take_turn()? {
            return Ok(Err(Unanswered::Limited(None)));
        }
        let presence = api::presence(user_id, &self.newest_cookie());
        self.service.note_answer(match presence {
            Err(Unanswered::Limited(asked)) => Some(asked),
            _ => None,
        });
        self.wait(0.0)?;
        Ok(presence)
    }

    /// Nothing can be launched with a refused cookie, so this waits until the user has signed in again.
    /// Returns whether the cookie was refused.
    fn wait_for_sign_in(&self) -> Result<bool, End> {
        let mut refused = false;
        loop {
            let answer = if self.take_turn()? { Some(api::validate_cookie(&self.newest_cookie())) } else { None };
            match answer {
                Some(Ok(())) => {
                    if refused {
                        self.log("The account is signed in again.");
                    }
                    return Ok(refused);
                }
                Some(Err(failure)) if ["COOKIE_INVALID", "COOKIE_MISSING"].contains(&failure.code.as_str()) => {
                    if !refused {
                        self.log("Roblox refused the cookie of the account.");
                        self.status("Waiting: sign in to this account again");
                        let (account, cookie) = (self.worker.account.clone(), self.newest_cookie());
                        (self.service.alarm)(Notice::SignIn { account, cookie });
                    }
                    refused = true;
                }
                // Without an answer nobody knows, that is no reason to begin waiting or to end it.
                answer => {
                    if answer.is_some_and(|answer| answer.is_err_and(|failure| failure.code == "RATE_LIMITED")) {
                        self.service.note_answer(Some(None));
                    }
                    if !refused {
                        return Ok(false);
                    }
                }
            }
            self.pause()?;
        }
    }

    /// Where to go. `server` is used again when no other one is given.
    fn destination(&mut self, server: String) -> Result<Option<Destination>, End> {
        let config = self.config();
        if !config.join_user {
            return Ok(Some(Destination {
                place_id: config.place_id.clone(),
                private_server: config.private_server.clone(),
                job_id: if config.job_id.is_empty() { server } else { config.job_id.clone() },
            }));
        }
        let user = &config.target_user;
        if self.target_id.is_none() {
            self.target_id = user.parse().ok().or_else(|| api::find_user_id(user, 1));
        }
        let Some(id) = self.target_id else {
            self.status(format!("Waiting: could not find user {user}"));
            return Ok(None);
        };
        let problem = match self.presence(id)? {
            // Tells the user, and goes on when the account is signed in again.
            Err(Unanswered::SignedOut) => {
                self.wait_for_sign_in()?;
                return Ok(None);
            }
            Err(_) => format!("Waiting: could not check {user}'s game"),
            Ok(presence) if !presence.in_game => format!("Waiting: {user} is not in a game"),
            Ok(Presence { place_id: Some(place), game_id: Some(server), .. }) if place > 0 && !server.is_empty() => {
                return Ok(Some(Destination {
                    place_id: place.to_string(),
                    private_server: String::new(),
                    job_id: server,
                }));
            }
            Ok(_) => format!("Waiting: {user}'s server is hidden"),
        };
        self.status(problem);
        Ok(None)
    }

    /// Follows a client that runs already.
    fn adopt(&mut self) -> Result<bool, End> {
        // One that was started outside of this program tells a moment later who plays.
        while self.service.owners.is_guessing(&self.user_id) {
            self.wait(1.0)?;
        }
        let found = self.service.owners.clients_of(&self.user_id);
        let Some(client) = found.last() else { return Ok(false) };
        self.log(format!("Adopted existing PID {} for user {}", client.pid, self.user_id));
        self.clients = found;
        Ok(true)
    }

    fn is_running(&self) -> bool {
        self.clients.last().is_some_and(|client| clients::is_running(*client))
    }

    fn is_loading(&self) -> bool {
        let now = chrono::Utc::now().timestamp_micros() as f64 / 1e6;
        let limit = seconds(LOADING).as_secs_f64();
        // The clock of the computer can be set back.
        self.clients.last().is_some_and(|client| (0.0..limit).contains(&(now - client.started())))
    }

    fn check(&self, target: &Destination) -> Result<Check, End> {
        let gone = |server: Option<String>| Check::Gone { server: server.unwrap_or_default() };
        if !self.is_running() {
            return Ok(gone(None));
        }
        let config = self.config();
        if !config.check_presence || self.is_loading() {
            return Ok(Check::InGame);
        }
        let presence = match self.presence(self.user_id.parse().unwrap_or_default())? {
            Ok(presence) => presence,
            Err(problem) => return Ok(Check::Unknown(problem)),
        };
        if !presence.online {
            return Ok(gone(presence.game_id));
        }
        if !config.check_place_id {
            return Ok(Check::InGame);
        }
        // Games can have several places, all of them belong to the first one.
        let place: Option<i64> = target.place_id.parse().ok();
        let same_game =
            presence.in_game && place.is_some() && (presence.place_id == place || presence.root_place_id == place);
        let other_server = config.join_user && presence.game_id.as_ref().is_some_and(|id| *id != target.job_id);
        Ok(if same_game && !other_server { Check::InGame } else { gone(presence.game_id) })
    }

    /// Returns whether all clients of the account are closed.
    fn close_clients(&mut self) -> Result<bool, End> {
        let mut clients = self.service.owners.clients_of(&self.user_id);
        clients.extend(&self.clients);
        clients.sort_by_key(|client| client.created);
        clients.dedup();
        let mut all_closed = true;
        for client in clients {
            all_closed &= self.close(client)?;
        }
        if all_closed {
            self.clients.clear();
        }
        Ok(all_closed)
    }

    fn close(&self, client: Identity) -> Result<bool, End> {
        let pid = client.pid;
        for attempt in 1..=3 {
            if !clients::is_running(client) {
                return Ok(true);
            }
            if let Err(problem) = kill_process(pid) {
                self.log(format!("Failed to terminate PID {pid} (attempt {attempt}/3): {problem}"));
            }
            for _ in 0..12 {
                if !clients::is_running(client) {
                    self.log(format!("Closed Roblox PID {pid}."));
                    return Ok(true);
                }
                self.wait(0.25)?;
            }
        }
        self.log(format!("Could not confirm Roblox PID {pid} closed."));
        Ok(false)
    }

    /// Starts Roblox and finds the new client. Returns whether that worked.
    fn launch(&mut self, target: &Destination) -> Result<bool, End> {
        // Another account may be starting. Stopping works while waiting for it.
        let _turn = loop {
            self.wait(0.0)?;
            match self.service.launching.try_lock() {
                Ok(turn) => break turn,
                Err(TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => self.wait(0.1)?,
            }
        };
        let before: HashSet<Identity> = clients::running().iter().map(|client| client.identity).collect();
        let Ok(launched) = self.service.launcher.launch(&self.worker.account, target) else {
            return Ok(false);
        };
        let start = Instant::now();
        self.count_launch(start)?;
        let same_user = launched.user_id == self.user_id && !launched.started.tracker.is_empty();
        let tracker = same_user.then_some(launched.started.tracker);
        while start.elapsed() < seconds(30.0) {
            self.wait(0.5)?;
            let clients = clients::running();
            let owners = self.service.owners.known(&clients);
            // At the end a guess is better than nothing, the client was started here after all.
            let is_last = start.elapsed() >= seconds(25.0);
            let is_own = |client: &Identity| {
                let owner = owners.get(client).filter(|owner| owner.user_id == self.user_id);
                owner.is_some_and(|owner| is_last || owner.is_sure(*client))
                    || tracker.is_some() && clients::tracker(client.pid) == tracker
            };
            let own: Vec<Identity> = clients
                .iter()
                .map(|client| client.identity)
                .filter(|client| !before.contains(client) && is_own(client))
                .collect();
            if let Some(client) = own.last() {
                self.log(format!("Tracked PID {} for user {}.", client.pid, self.user_id));
                if own.len() > 1 {
                    self.log(format!("Detected {} matching Roblox processes.", own.len()));
                }
                self.clients = own;
                return Ok(true);
            }
        }
        self.log("Could not resolve the new Roblox process to the account.");
        Ok(false)
    }

    /// Ends the worker after five launches in two minutes when the user wants that.
    /// The last client stays open.
    fn count_launch(&mut self, now: Instant) -> Result<(), End> {
        if !self.config().temp_lock {
            return Ok(());
        }
        self.launches.push_back(now);
        while self.launches.front().is_some_and(|first| now.duration_since(*first) >= seconds(120.0)) {
            self.launches.pop_front();
        }
        if self.launches.len() < 5 {
            return Ok(());
        }
        self.log("Locked after repeated launches.");
        self.fail("STOPPED: temporary lock after repeated launches")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, reply_with, set};
    use crate::platform::fake::{self, World};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Setup {
        service: Arc<AutoRejoin>,
        world: World,
        _folder: tempfile::TempDir,
    }

    fn setup() -> Setup {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        let record = json!({"cookie": "c", "user_id": "33"});
        store.insert("A", record.as_object().unwrap().clone(), false).unwrap();
        let settings = Settings::new(folder.path());
        let launcher = Arc::new(LaunchService::new(store.clone(), settings.clone()));
        let owners = Arc::new(Owners::new(store.clone()));
        let service = Arc::new(AutoRejoin::open(folder.path(), store, settings, launcher, owners, || {}));
        Setup { service, world, _folder: folder }
    }

    fn worker(config: Config) -> Worker {
        Worker {
            account: "A".into(),
            config,
            stop: Stop::new(),
            alive: AtomicBool::new(true),
            status: Mutex::default(),
        }
    }

    fn place() -> Config {
        Config { place_id: "10".into(), max_retries: 2, ..Config::default() }
    }

    fn user() -> Config {
        Config { join_user: true, target_user: "77".into(), ..place() }
    }

    fn run<'a>(setup: &'a Setup, worker: &'a Worker) -> Run<'a> {
        Run { user_id: "33".into(), cookie: "c".into(), ..Run::new(&setup.service, worker) }
    }

    fn now() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
    }

    /// Answers every presence request with the next entry, the last one stays.
    fn presences(answers: &[Value]) {
        let answers = answers.to_vec();
        let next = RefCell::new(0);
        set(move |request| {
            if request.url.contains("logout") {
                return reply_with(403, "x-csrf-token", "t");
            }
            let mut index = next.borrow_mut();
            let answer = &answers[(*index).min(answers.len() - 1)];
            *index += 1;
            reply(200, &json!({"userPresences": [answer]}).to_string())
        });
    }

    fn in_game(place: i64, server: &str) -> Value {
        json!({"userPresenceType": 2, "placeId": place, "gameId": server, "rootPlaceId": 10})
    }

    #[test]
    fn settings_are_kept_like_the_original() {
        let setup = setup();
        let config = Config { private_server: "code".into(), check_interval: 25, ..place() };
        setup.service.save(&["A".into(), "B".into()], &config).unwrap();
        setup.service.save(&["A".into()], &user()).unwrap();
        assert_eq!(setup.service.configs(), [("A".into(), user()), ("B".into(), config)]);
        let old = Config::from_json(&json!({"place_id": 5, "check_interval": "7", "job_id": null}));
        assert_eq!(old, Config { place_id: "5".into(), check_interval: 7, ..Config::default() });
        setup.service.remove("A").unwrap();
        assert_eq!(setup.service.configs().len(), 1);
    }

    #[test]
    fn accounts_that_cannot_be_watched_say_why() {
        let setup = setup();
        for (config, problem) in [
            (Config::default(), "ERROR: no place_id"),
            (Config { join_user: true, ..Config::default() }, "ERROR: no target user"),
            (Config { target_user: "0".into(), ..user() }, "ERROR: no target user"),
        ] {
            let worker = worker(config);
            assert!(Run::new(&setup.service, &worker).follow().is_err());
            assert_eq!(*lock(&worker.status), problem);
        }
        let other = Worker { account: "gone".into(), ..worker(place()) };
        assert!(Run::new(&setup.service, &other).follow().is_err());
        assert_eq!(*lock(&other.status), "ERROR: account not found");
    }

    #[test]
    fn a_check_needs_the_client_and_the_right_game() {
        let setup = setup();
        let worker = worker(place());
        let mut run = run(&setup, &worker);
        let target = Destination { place_id: "10".into(), ..Destination::default() };
        let check = |answer: Value, run: &Run| {
            presences(&[answer]);
            match run.check(&target).ok().unwrap() {
                Check::InGame => "in game".to_owned(),
                Check::Unknown(_) => "unknown".to_owned(),
                Check::Gone { server } => format!("gone {server}"),
            }
        };
        assert_eq!(check(in_game(10, "s"), &run), "gone ");
        run.clients = vec![setup.world.start(1, 5000.0, "")];
        assert_eq!(check(in_game(10, "s"), &run), "in game");
        assert_eq!(check(in_game(99, "s"), &run), "in game");
        let elsewhere = json!({"userPresenceType": 2, "placeId": 99, "rootPlaceId": 99, "gameId": "s"});
        assert_eq!(check(elsewhere, &run), "gone s");
        assert_eq!(check(json!({"userPresenceType": 1}), &run), "gone ");
        run.clients = vec![setup.world.start(2, now(), "")];
        assert_eq!(check(json!({"userPresenceType": 1}), &run), "in game", "it is still loading");
        run.clients = vec![setup.world.start(3, now() + 3600.0, "")];
        assert_eq!(check(json!({"userPresenceType": 1}), &run), "gone ", "the clock was wrong");
        set(|_| reply(500, ""));
        assert!(matches!(run.check(&target), Ok(Check::Unknown(Unanswered::NoAnswer))));
    }

    #[test]
    fn a_new_cookie_is_used_at_once() {
        let setup = setup();
        let worker = worker(place());
        let mut run = run(&setup, &worker);
        run.clients = vec![setup.world.start(1, 5000.0, "")];
        set(|request| {
            if request.url.contains("logout") {
                return reply_with(403, "x-csrf-token", "t");
            }
            let is_new = request.headers.iter().any(|(_, value)| value.contains("new"));
            let answer = json!({"userPresences": [{"userPresenceType": 0}]});
            if is_new { reply(200, &answer.to_string()) } else { reply(401, "") }
        });
        let target = Destination { place_id: "10".into(), ..Destination::default() };
        assert!(matches!(run.check(&target), Ok(Check::Unknown(Unanswered::SignedOut))));
        let record = json!({"cookie": "new", "user_id": "33"});
        setup.service.store.insert("A", record.as_object().unwrap().clone(), true).unwrap();
        assert!(matches!(run.check(&target), Ok(Check::Gone { .. })));
    }

    #[test]
    fn a_followed_user_is_joined_in_the_same_server() {
        let setup = setup();
        let worker = worker(user());
        let mut run = run(&setup, &worker);
        presences(&[
            json!({"userPresenceType": 1}),
            json!({"userPresenceType": 2, "placeId": 10}),
            in_game(10, "first"),
            in_game(20, "second"),
        ]);
        for expected in ["77 is not in a game", "77's server is hidden"] {
            assert!(run.destination("old".into()).ok().unwrap().is_none());
            assert_eq!(*lock(&worker.status), format!("Waiting: {expected}"));
        }
        for (place, server) in [("10", "first"), ("20", "second")] {
            let target = run.destination("old".into()).ok().unwrap().unwrap();
            assert_eq!((target.place_id.as_str(), target.job_id.as_str()), (place, server));
        }
        run.clients = vec![setup.world.start(1, 5000.0, "")];
        let target = |server: &str| Destination { place_id: "10".into(), job_id: server.into(), ..Destination::default() };
        presences(&[in_game(10, "first")]);
        assert!(matches!(run.check(&target("first")), Ok(Check::InGame)));
        assert!(matches!(run.check(&target("other")), Ok(Check::Gone { .. })));
    }

    #[test]
    fn a_running_client_is_adopted_and_left_alone() {
        let setup = setup();
        let client = setup.world.start(7, 5000.0, "");
        setup.world.log(5001, "a", "userid:33,");
        let worker = Arc::new(worker(place()));
        let mut run = run(&setup, &worker);
        presences(&[in_game(10, "s")]);
        let other = worker.clone();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            other.stop.stop();
        });
        assert!(run.follow().is_err());
        stopper.join().unwrap();
        assert_eq!(run.clients, [client]);
        assert!(setup.world.ended().is_empty());
        assert_eq!(*lock(&worker.status), "ACTIVE - Place 10");
    }

    #[test]
    fn a_lost_account_joins_again() {
        let setup = setup();
        setup.world.install_roblox(100);
        set(|request| match request.url.as_str() {
            url if url.contains("logout") => reply_with(403, "x-csrf-token", "t"),
            url if url.contains("authentication-ticket") => {
                let mut answer = reply_with(200, "rbx-authentication-ticket", "T")?;
                if request.headers.iter().all(|(name, _)| !name.eq_ignore_ascii_case("x-csrf-token")) {
                    answer = reply_with(403, "x-csrf-token", "t")?;
                }
                Ok(answer)
            }
            _ => reply(200, &json!({"userPresences": [in_game(10, "s")]}).to_string()),
        });
        let worker = Arc::new(worker(place()));
        let other = worker.clone();
        let user = thread::spawn(move || {
            let wait_for = |pid: u32| {
                let start = Instant::now();
                while fake::processes(&[]).iter().all(|client| client.identity.pid != pid)
                    || !lock(&other.status).starts_with("ACTIVE")
                {
                    assert!(start.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(5));
                }
            };
            wait_for(100);
            fake::kill_process(100).unwrap();
            wait_for(101);
            other.stop.stop();
        });
        let mut run = run(&setup, &worker);
        assert!(run.follow().is_err());
        user.join().unwrap();
        assert_eq!(run.clients.last().map(|client| client.pid), Some(101));
        let links = setup.world.links();
        assert_eq!(links.len(), 2);
        assert!(links.iter().all(|link| link.contains("&placeId=10&")));
    }

    /// Lets launches work. An account is in its game when its client has run for so many seconds.
    fn load_for(time: f64) {
        set(move |request| match request.url.as_str() {
            url if url.contains("logout") => reply_with(403, "x-csrf-token", "t"),
            url if url.contains("authenticated") => reply(200, "{}"),
            url if url.contains("authentication-ticket") => {
                let has_token = request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("x-csrf-token"));
                let (status, name) = if has_token { (200, "rbx-authentication-ticket") } else { (403, "x-csrf-token") };
                reply_with(status, name, "T")
            }
            _ => {
                let clients = fake::processes(&[]);
                let age = clients.last().map_or(0.0, |client| now() - client.identity.started());
                let is_there = age >= seconds(time).as_secs_f64();
                let answer = if is_there { in_game(10, "s") } else { json!({"userPresenceType": 1}) };
                reply(200, &json!({"userPresences": [answer]}).to_string())
            }
        });
    }

    #[test]
    fn a_game_that_loads_slowly_is_not_closed() {
        let setup = setup();
        setup.world.install_roblox(100);
        load_for(60.0);
        let worker = Arc::new(worker(place()));
        let other = worker.clone();
        let stopper = thread::spawn(move || {
            thread::sleep(seconds(200.0));
            other.stop.stop();
        });
        assert!(run(&setup, &worker).follow().is_err());
        stopper.join().unwrap();
        assert!(setup.world.ended().is_empty());
        assert_eq!(setup.world.links().len(), 1);
    }

    #[test]
    fn a_game_that_never_loads_is_started_again() {
        let setup = setup();
        setup.world.install_roblox(100);
        load_for(f64::from(u32::MAX));
        let worker = Arc::new(worker(place()));
        let other = worker.clone();
        let started = Instant::now();
        let stopper = thread::spawn(move || {
            while fake::processes(&[]).iter().all(|client| client.identity.pid != 101) {
                assert!(started.elapsed() < Duration::from_secs(10));
                thread::sleep(Duration::from_millis(5));
            }
            other.stop.stop();
            started.elapsed()
        });
        assert!(run(&setup, &worker).follow().is_err());
        assert!(stopper.join().unwrap() > seconds(LOADING));
        assert_eq!(setup.world.ended(), [100]);
    }

    #[test]
    fn a_client_that_comes_later_is_adopted() {
        let setup = setup();
        setup.world.start(7, 5000.0, "");
        setup.world.log(5001, "a", "userid:33,");
        setup.world.log(6001, "b", "userid:33,");
        presences(&[in_game(10, "s")]);
        let worker = Arc::new(worker(place()));
        let other = worker.clone();
        let user = thread::spawn(move || {
            let start = Instant::now();
            while !lock(&other.status).starts_with("ACTIVE") {
                assert!(start.elapsed() < Duration::from_secs(10));
                thread::sleep(Duration::from_millis(2));
            }
            fake::kill_process(7).unwrap();
            let second = fake::start(8, 6000.0, "");
            thread::sleep(seconds(60.0));
            other.stop.stop();
            second
        });
        let mut run = run(&setup, &worker);
        assert!(run.follow().is_err());
        assert_eq!(run.clients, [user.join().unwrap()]);
        assert_eq!(setup.world.ended(), [7], "the new client stays");
        assert!(setup.world.links().is_empty());
    }

    #[test]
    fn a_client_of_somebody_else_is_not_closed_because_of_a_guess() {
        let setup = setup();
        let worker = worker(place());
        let mut run = run(&setup, &worker);
        // Somebody starts another account by hand. Its log is still missing, and an older one names this account.
        setup.world.start(1, now() - 2.0, "");
        setup.world.log(now() as i64 - 1, "a", "userid:33,");
        assert!(matches!(run.close_clients(), Ok(true)));
        assert!(setup.world.ended().is_empty());
        let service = setup.service.clone();
        let logs = thread::spawn(move || {
            assert!(service.owners.is_guessing("33"));
            thread::sleep(Duration::from_millis(50));
            fake::write_log(now() as i64, "b", "userid:44,");
            fake::keep_open(1, "b");
        });
        assert!(matches!(run.adopt(), Ok(false)));
        logs.join().unwrap();
        assert!(run.clients.is_empty());
    }

    #[test]
    fn clients_are_closed_before_the_next_launch() {
        let setup = setup();
        let worker = worker(place());
        let mut run = run(&setup, &worker);
        let first = setup.world.start(1, 5000.0, "");
        setup.world.start(2, 5100.0, "");
        setup.world.log(5101, "b", "userid:33,");
        setup.world.keep_open(2, "b");
        run.clients = vec![first];
        assert!(matches!(run.close_clients(), Ok(true)));
        assert_eq!(setup.world.ended(), [1, 2]);
        run.clients = vec![setup.world.start(3, 5200.0, "")];
        setup.world.stick(3);
        assert!(matches!(run.close_clients(), Ok(false)));
        assert_eq!(run.clients.len(), 1);
    }

    #[test]
    fn launches_stop_after_five_in_two_minutes() {
        let setup = setup();
        let locked = worker(Config { temp_lock: true, ..place() });
        let mut run = run(&setup, &locked);
        let start = Instant::now();
        for part in [0.0, 30.0, 60.0, 90.0, 120.0] {
            assert!(run.count_launch(start + seconds(part)).is_ok());
        }
        assert!(run.count_launch(start + seconds(121.0)).is_err());
        let free = worker(place());
        let mut run = Run::new(&setup.service, &free);
        assert!((0..10).all(|_| run.count_launch(start).is_ok()));
    }

    #[test]
    fn a_stop_ends_the_wait_for_another_launch() {
        let setup = setup();
        let worker = Arc::new(worker(place()));
        let mut run = run(&setup, &worker);
        let turn = setup.service.launching.lock().unwrap();
        let other = worker.clone();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            other.stop.stop();
        });
        assert!(run.launch(&Destination::default()).is_err());
        stopper.join().unwrap();
        drop(turn);
        assert!(run.launch(&Destination::default()).is_err());
    }

    #[test]
    fn failed_launches_are_counted() {
        let setup = setup();
        let worker = worker(place());
        let requests = Rc::new(RefCell::new(0));
        let count = requests.clone();
        set(move |request| {
            *count.borrow_mut() += 1;
            reply(if TEST_PAGES.contains(&request.url.as_str()) { 204 } else { 500 }, "")
        });
        assert!(Run::new(&setup.service, &worker).follow().is_err());
        assert_eq!(*lock(&worker.status), "STOPPED: max retries");
        assert!(*requests.borrow() > 1);
        assert!(fake::processes(&[]).is_empty());
    }

    /// Follows until the status begins with `wanted`, then stops.
    fn follow_until(run: &mut Run, worker: &Arc<Worker>, wanted: &'static str) {
        let other = worker.clone();
        let user = thread::spawn(move || {
            let start = Instant::now();
            while !lock(&other.status).starts_with(wanted) && start.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(2));
            }
            other.stop.stop();
        });
        assert!(run.follow().is_err());
        user.join().unwrap();
        assert!(lock(&worker.status).starts_with(wanted), "{}", lock(&worker.status));
    }

    #[test]
    fn missing_internet_does_not_end_the_watch() {
        let setup = setup();
        let worker = Arc::new(worker(place()));
        set(|_| reply(500, ""));
        follow_until(&mut Run::new(&setup.service, &worker), &worker, "Waiting: no internet");
    }

    #[test]
    fn checks_without_an_answer_are_shown() {
        let setup = setup();
        setup.world.start(7, 5000.0, "");
        setup.world.log(5001, "a", "userid:33,");
        for (status, text) in [(500, "Waiting: no answer from Roblox"), (429, "Waiting: Roblox is limiting")] {
            let worker = Arc::new(worker(place()));
            set(move |_| reply(status, ""));
            follow_until(&mut run(&setup, &worker), &worker, text);
        }
        assert!(setup.world.ended().is_empty());
    }

    #[test]
    fn a_refused_cookie_waits_for_the_next_sign_in() {
        let setup = setup();
        let client = setup.world.start(7, 5000.0, "");
        setup.world.log(5001, "a", "userid:33,");
        // Roblox still says that the account plays, but no longer where.
        set(|request| {
            if request.url.contains("logout") {
                return reply_with(403, "x-csrf-token", "t");
            }
            let is_new = request.headers.iter().any(|(_, value)| value.contains("new"));
            if request.url.contains("authenticated") {
                return reply(if is_new { 200 } else { 401 }, "{}");
            }
            let answer = if is_new { in_game(10, "s") } else { json!({"userPresenceType": 2}) };
            reply(200, &json!({"userPresences": [answer]}).to_string())
        });
        let worker = Arc::new(worker(place()));
        let (other, store) = (worker.clone(), setup.service.store.clone());
        let user = thread::spawn(move || {
            let wait_for = |wanted: &str| {
                let start = Instant::now();
                while !lock(&other.status).starts_with(wanted) {
                    assert!(start.elapsed() < Duration::from_secs(10), "{}", lock(&other.status));
                    thread::sleep(Duration::from_millis(2));
                }
            };
            wait_for("Waiting: sign in");
            let record = json!({"cookie": "new", "user_id": "33"});
            store.insert("A", record.as_object().unwrap().clone(), true).unwrap();
            wait_for("ACTIVE");
            thread::sleep(Duration::from_millis(100));
            other.stop.stop();
        });
        let mut run = run(&setup, &worker);
        assert!(run.follow().is_err());
        user.join().unwrap();
        assert_eq!(*lock(&worker.status), "ACTIVE - Place 10");
        assert_eq!(run.clients, [client]);
        assert!(setup.world.ended().is_empty());
    }

    #[test]
    fn roblox_is_left_alone_after_too_many_requests() {
        let setup = setup();
        let (first, second) = (worker(place()), worker(place()));
        let requests = Rc::new(RefCell::new(0));
        let count = requests.clone();
        set(move |_| {
            *count.borrow_mut() += 1;
            reply_with(429, "retry-after", "200")
        });
        let limited = |answer: Result<_, End>| matches!(answer, Ok(Err(Unanswered::Limited(_))));
        assert!(limited(run(&setup, &first).presence(33)));
        assert!(limited(run(&setup, &second).presence(33)));
        assert_eq!(*requests.borrow(), 1);
        lock(&setup.service.turn).next = None;
        presences(&[in_game(10, "s")]);
        assert!(matches!(run(&setup, &second).presence(33), Ok(Ok(_))));
        assert_eq!(lock(&setup.service.turn).refusals, 0);
    }

    #[test]
    fn only_real_pages_are_used_for_the_internet_check() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        assert_eq!(connectivity_pages(&settings).len(), 2);
        settings.save("connectivity_check_urls", json!(["ftp://a", " https://b.c/d ", "http://", 5])).unwrap();
        assert_eq!(connectivity_pages(&settings), ["https://b.c/d"]);
    }
}
