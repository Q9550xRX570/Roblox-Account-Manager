//! Brings several accounts into one public server and looks whether all of them have arrived.
//!
//! Nobody can reserve a server, and Roblox puts an account somewhere else when the chosen one has no room any more. So
//! the server of every account is checked with its own cookie, who is somewhere else is sent again, and when there is no
//! room all of them go to another server.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::client_list;
use super::clients::{self, Owners};
use super::launching::{self, LaunchService, STOPS_BATCH, Scheduled, Searching};
use crate::accounts::store::AccountStore;
use crate::core::{Failure, Outcome, Settings, Stop};
use crate::platform::process::Identity;
use crate::roblox::api::{self, Presence, Unanswered};
use crate::roblox::launch::Destination;
use crate::roblox::servers;
use crate::say;

/// The code of the failure when some accounts did not arrive.
pub const NOT_TOGETHER: &str = "NOT_TOGETHER";

/// How often accounts are sent, the first time counts.
pub const TRIES: &str = "same_server_tries";
pub const TRIES_DEFAULT: i64 = 4;
pub const TRIES_RANGE: std::ops::RangeInclusive<i64> = 1..=10;

/// So many seconds Roblox can still show the game from before.
const OLD_ANSWER: f64 = 90.0;
/// A client without a game loads at most this many seconds, next to many others that can take long.
const LOADING: f64 = 180.0;
/// A client starts at most this many seconds after it was launched, Roblox can be updated first.
const START: f64 = 120.0;
/// Between two looks at the accounts, and between two questions to Roblox.
const PAUSE: f64 = 5.0;
const QUESTION: f64 = 0.4;
/// So often in a row an account has to be somewhere else. A game can move it while somebody looks.
const SURE: u32 = 2;
/// So often accounts are sent to the same server before another one is chosen.
const SAME_SERVER: u32 = 2;
/// The list of servers can only be seen three times a minute.
const LIST_PAUSE: f64 = 25.0;

/// Tests do not have so much time.
fn seconds(value: f64) -> Duration {
    Duration::from_secs_f64(if cfg!(test) { value / 400.0 } else { value })
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

/// Where an account is on its way to the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Waiting,
    Loading,
    Together,
    /// In another server.
    Elsewhere,
    /// Roblox runs, but the account is in no game.
    Stuck,
    /// Roblox did not start or was closed.
    Closed,
    /// It cannot be started, for example because its cookie was refused.
    Failed,
    /// Roblox did not say where it is.
    Unknown,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting",
            Self::Loading => "Loading",
            Self::Together => "Together",
            Self::Elsewhere => "Other server",
            Self::Stuck => "Not in the game",
            Self::Closed => "Roblox is closed",
            Self::Failed => "Could not start",
            Self::Unknown => "Could not be checked",
        }
    }

    /// Whether the account is sent again.
    fn is_apart(self) -> bool {
        matches!(self, Self::Elsewhere | Self::Stuck | Self::Closed)
    }
}

/// What happens right now.
#[derive(Clone, Debug, PartialEq)]
pub enum Doing {
    Searching,
    Launching,
    Checking,
    /// Nothing any more, with the result for the user.
    Ended(String),
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub accounts: Vec<(String, Stage)>,
    pub attempt: i64,
    pub tries: i64,
    pub doing: Doing,
}

impl Progress {
    pub fn together(&self) -> usize {
        self.accounts.iter().filter(|(_, stage)| *stage == Stage::Together).count()
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.doing, Doing::Ended(_))
    }
}

/// How the server is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    /// The one with the fewest players.
    Emptiest,
    /// The one that answers this computer the fastest.
    Nearest,
}

pub struct SameServer {
    store: Arc<AccountStore>,
    settings: Settings,
    launcher: Arc<LaunchService>,
    owners: Arc<Owners>,
    running: AtomicBool,
    stop: Mutex<Stop>,
    progress: Mutex<Option<Progress>>,
    /// Called when the progress changes.
    changed: Box<dyn Fn() + Send + Sync>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Allows the next run when it is dropped.
struct Running<'a>(&'a SameServer);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

/// The user has stopped it.
struct Stopped;

/// Why a run ended before all accounts are together.
enum End {
    Stopped,
    Failed(Failure),
}

impl From<Stopped> for End {
    fn from(_: Stopped) -> Self {
        Self::Stopped
    }
}

impl SameServer {
    pub fn new(
        store: Arc<AccountStore>,
        settings: Settings,
        launcher: Arc<LaunchService>,
        owners: Arc<Owners>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (running, stop, progress) = (AtomicBool::new(false), Mutex::default(), Mutex::default());
        Self { store, settings, launcher, owners, running, stop, progress, changed: Box::new(changed) }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Ends the run. Clients that are open stay open.
    pub fn stop(&self) {
        lock(&self.stop).stop();
    }

    /// The run of right now or the last one.
    pub fn progress(&self) -> Option<Progress> {
        lock(&self.progress).clone()
    }

    /// Only for pictures and tests, a run sets it itself.
    pub fn show(&self, progress: Progress) {
        *lock(&self.progress) = Some(progress);
        (self.changed)();
    }

    /// Sends the accounts into one server and stays until they are there, it has failed too often or it was stopped.
    pub fn run(&self, usernames: &[String], place_id: &str, choose: Choose) -> Outcome {
        if self.running.swap(true, Ordering::AcqRel) {
            let text = "Other accounts are brought together right now. Wait until they are, or stop it first.";
            return Err(Failure::new("SAME_SERVER_BUSY", "Same Server", text));
        }
        let _running = Running(self);
        let stop = self.launcher.begin();
        *lock(&self.stop) = stop.0.clone();
        let _held = self.launcher.hold(usernames);
        let usernames = self.launcher.order(usernames);
        let tries = self.settings.integer(TRIES, TRIES_DEFAULT, TRIES_RANGE);
        say!("[INFO] same_server: {} accounts -> place {place_id}, at most {tries} tries", usernames.len());
        let members = usernames.iter().map(|name| Member::new(name)).collect();
        let (attempt, doing) = (1, Doing::Searching);
        let mut run = Run {
            service: self,
            stop: stop.0.clone(),
            place_id: place_id.to_owned(),
            choose,
            members,
            tried: Vec::new(),
            attempt,
            tries,
            doing,
            question: None,
        };
        let result = run.follow();
        let (text, result) = match result {
            Ok(()) => (format!("All {} accounts are in the same server.", usernames.len()), Ok(())),
            Err(End::Stopped) => ("Stopped. Clients that are open stay open.".to_owned(), Ok(())),
            Err(End::Failed(failure)) => (failure.message.clone(), Err(failure)),
        };
        say!("[INFO] same_server: {text}");
        run.tell(Doing::Ended(text));
        result
    }
}

/// One account on its way.
struct Member {
    name: String,
    user_id: Option<u64>,
    stage: Stage,
    launch: Option<Scheduled>,
    client: Option<Identity>,
    /// Where Roblox saw the account the last time: in a server, or in none. Nothing when it was not asked.
    last: Option<Option<String>>,
    /// The same from before the launch. Roblox can go on telling it for a while.
    before: Option<Option<String>>,
    /// How often in a row it was somewhere else, or its client was gone.
    misses: u32,
    /// Why it could not be started.
    problem: String,
}

impl Member {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            user_id: None,
            stage: Stage::Waiting,
            launch: None,
            client: None,
            last: None,
            before: None,
            misses: 0,
            problem: String::new(),
        }
    }

    /// Counts a look that says the account is not where it should be.
    fn miss(&mut self, stage: Stage) -> Stage {
        self.misses += 1;
        if self.misses >= SURE { stage } else { Stage::Loading }
    }

    /// Decides where the account is. `age` is how long its client runs, in seconds.
    fn judge(&mut self, presence: &Presence, age: f64, place_id: &str, job_id: &str) -> Stage {
        let server = presence.game_id.as_deref().filter(|id| !id.is_empty());
        if presence.in_game && server == Some(job_id) {
            return Stage::Together;
        }
        let Some(server) = server else {
            self.misses = 0;
            return match (age < LOADING, presence.in_game) {
                (true, _) => Stage::Loading,
                // In a game, but Roblox hides which one.
                (false, true) => Stage::Unknown,
                (false, false) => Stage::Stuck,
            };
        };
        let is_old = self.before.as_ref().is_none_or(|before| before.as_deref() == Some(server));
        let place: Option<i64> = place_id.parse().ok();
        // The game itself has moved the account to another of its places, after it was in the server.
        if !is_old && presence.place_id != place && presence.root_place_id == place {
            return Stage::Together;
        }
        if is_old && age < OLD_ANSWER {
            self.misses = 0;
            return Stage::Loading;
        }
        self.miss(Stage::Elsewhere)
    }
}

struct Run<'a> {
    service: &'a SameServer,
    stop: Stop,
    place_id: String,
    choose: Choose,
    members: Vec<Member>,
    /// Servers without room.
    tried: Vec<String>,
    attempt: i64,
    tries: i64,
    doing: Doing,
    /// When Roblox may be asked again.
    question: Option<Instant>,
}

impl Run<'_> {
    fn tell(&mut self, doing: Doing) {
        self.doing = doing;
        self.show();
    }

    fn show(&self) {
        let accounts = self.members.iter().map(|member| (member.name.clone(), member.stage)).collect();
        let (attempt, tries, doing) = (self.attempt, self.tries, self.doing.clone());
        let progress = Progress { accounts, attempt, tries, doing };
        if self.service.progress().as_ref() != Some(&progress) {
            self.service.show(progress);
        }
    }

    fn wait(&self, time: f64) -> Result<(), Stopped> {
        if self.stop.wait(seconds(time)) { Err(Stopped) } else { Ok(()) }
    }

    fn cookie(&self, name: &str) -> String {
        self.service.store.get(name).map(|account| account.cookie).unwrap_or_default()
    }

    fn follow(&mut self) -> Result<(), End> {
        self.tell(Doing::Searching);
        // Otherwise an answer about the game from before looks like another server.
        for index in 0..self.members.len() {
            let _ = self.ask(index)?;
        }
        let mut server = self.find_server(self.members.len())?;
        let mut sent = 1;
        self.send(&server, |_| true)?;
        loop {
            self.check(&mut server)?;
            let apart: Vec<usize> =
                (0..self.members.len()).filter(|index| self.members[*index].stage.is_apart()).collect();
            let Some(first) = apart.first() else { return self.result(None) };
            if self.attempt >= self.tries {
                return self.result(None);
            }
            self.attempt += 1;
            let has_room = if sent < SAME_SERVER {
                servers::has_room(&self.place_id, &server, &self.cookie(&self.members[*first].name)) != Some(false)
            } else {
                false
            };
            self.wait(0.0)?;
            if has_room {
                sent += 1;
                say!("[INFO] same_server: {} account(s) are sent to the server again", apart.len());
                self.send(&server, Stage::is_apart)?;
                continue;
            }
            say!("[INFO] same_server: the server has no room for all of them, another one is chosen");
            self.tried.push(server);
            self.tell(Doing::Searching);
            // Whose client was closed after it had arrived does not want to play any more.
            let running = clients::running();
            let is_open = |client: Identity| running.iter().any(|running| running.identity == client);
            for member in self.members.iter_mut().filter(|member| !member.stage.is_apart()) {
                if member.stage != Stage::Failed && !member.client.is_none_or(is_open) {
                    (member.stage, member.problem) = (Stage::Failed, Stage::Closed.name().into());
                }
            }
            let moving = self.members.iter().filter(|member| member.stage != Stage::Failed).count();
            server = match self.find_server(moving) {
                Ok(server) => server,
                Err(End::Failed(failure)) => return self.result(Some(failure)),
                Err(end) => return Err(end),
            };
            sent = 1;
            self.send(&server, |stage| stage != Stage::Failed)?;
        }
    }

    /// Finds a server with room for so many accounts that was not tried yet.
    fn find_server(&self, room: usize) -> Result<String, End> {
        const TRIES: u32 = 3;
        for attempt in 1.. {
            let found = match self.choose {
                Choose::Emptiest => launching::smallest_server(&self.place_id, room as i64, &self.tried).map(Some),
                Choose::Nearest => {
                    // Without a turn somebody else measures. Nothing breaks, the button just does not say so.
                    let _searching = Searching::new(self.service.launcher.clone());
                    let names: Vec<String> = self
                        .members
                        .iter()
                        .filter(|member| member.stage != Stage::Failed)
                        .map(|m| m.name.clone())
                        .collect();
                    let names = &names[..room.min(names.len())];
                    self.service.launcher.nearest_server(names, &self.place_id, &self.tried, &self.stop)
                }
            };
            self.wait(0.0)?;
            match found {
                Ok(Some(server)) => return Ok(server),
                Ok(None) => return Err(End::Stopped),
                // The first time the user can press the button again, later the accounts are on their way already.
                Err(failure)
                    if !self.tried.is_empty() && failure.code.starts_with("SERVER_LIST_") && attempt < TRIES =>
                {
                    say!("[WARNING] same_server: {} Trying again in {LIST_PAUSE}s.", failure.message);
                    self.wait(LIST_PAUSE)?;
                }
                Err(failure) => return Err(End::Failed(failure)),
            }
        }
        unreachable!("the last attempt returns")
    }

    /// Starts the accounts whose stage is chosen, after their old clients are closed.
    fn send(&mut self, server: &str, chosen: impl Fn(Stage) -> bool) -> Result<(), End> {
        let target = Destination { place_id: self.place_id.clone(), job_id: server.into(), ..Destination::default() };
        let chosen: Vec<usize> = (0..self.members.len()).filter(|index| chosen(self.members[*index].stage)).collect();
        // All of them go before the first one starts, so they do not take the power from the new ones.
        for index in &chosen {
            self.close(*index)?;
            self.members[*index].stage = Stage::Waiting;
        }
        self.tell(Doing::Launching);
        let delay = launching::launch_delay(&self.service.settings);
        for (count, index) in chosen.iter().enumerate() {
            if count > 0 && self.stop.wait(delay) || self.stop.is_stopped() {
                return Err(End::Stopped);
            }
            let result = self.service.launcher.send(&self.members[*index].name, &target);
            let member = &mut self.members[*index];
            (member.client, member.misses, member.before) = (None, 0, member.last.take());
            match result {
                Ok(launch) => {
                    say!("[SUCCESS] same_server {}: OK", member.name);
                    (member.launch, member.stage) = (Some(launch), Stage::Loading);
                }
                Err(failure) if STOPS_BATCH.contains(&failure.code.as_str()) => return Err(End::Failed(failure)),
                Err(failure) => {
                    say!("[ERROR] same_server {}: FAIL", member.name);
                    member.problem = format!("{} - {}", failure.code, failure.message);
                    (member.launch, member.stage) =
                        (None, if failure.retryable { Stage::Closed } else { Stage::Failed });
                }
            }
            self.show();
        }
        Ok(())
    }

    /// Closes the clients that surely belong to an account.
    fn close(&self, index: usize) -> Result<(), Stopped> {
        let member = &self.members[index];
        let Some(launch) = &member.launch else { return Ok(()) };
        let mut clients = client_list::started_by(&self.service.owners, launch);
        if !launch.user_id.is_empty() {
            clients.extend(self.service.owners.clients_of(&launch.user_id));
        }
        clients.sort_unstable();
        clients.dedup();
        if clients.is_empty() {
            return Ok(());
        }
        if client_list::close(&clients) > 0 {
            say!("[WARNING] same_server: a client of {} could not be closed", member.name);
            return Ok(());
        }
        for _ in 0..12 {
            if !clients.iter().any(|client| clients::is_running(*client)) {
                break;
            }
            self.wait(0.25)?;
        }
        Ok(())
    }

    /// Looks at the accounts until it is known for each of them where it is.
    fn check(&mut self, server: &mut String) -> Result<(), Stopped> {
        self.tell(Doing::Checking);
        let (start, longest) = (Instant::now(), seconds(START + LOADING + 60.0));
        loop {
            for index in 0..self.members.len() {
                if self.members[index].stage == Stage::Loading {
                    self.look(index, server)?;
                    self.show();
                }
            }
            let mut loading = self.members.iter_mut().filter(|member| member.stage == Stage::Loading).peekable();
            if loading.peek().is_none() {
                break;
            }
            if start.elapsed() >= longest {
                loading.for_each(|member| member.stage = Stage::Unknown);
                break;
            }
            self.wait(PAUSE)?;
        }
        self.accept_other_server(server);
        self.show();
        Ok(())
    }

    /// A game can move everybody to the same new server. Then they are together, only not where they were sent.
    fn accept_other_server(&mut self, server: &mut String) {
        let active = || self.members.iter().filter(|member| member.stage != Stage::Failed);
        let Some(Some(Some(other))) = active().next().map(|member| member.last.clone()) else { return };
        let is_there = |member: &Member| member.stage == Stage::Elsewhere && member.last == Some(Some(other.clone()));
        if active().count() > 1 && active().all(is_there) {
            say!("[INFO] same_server: all of them are together in another server");
            for member in &mut self.members {
                if member.stage == Stage::Elsewhere {
                    member.stage = Stage::Together;
                }
            }
            *server = other;
        }
    }

    /// Looks once where an account is.
    fn look(&mut self, index: usize, server: &str) -> Result<(), Stopped> {
        let Some(launch) = self.members[index].launch.clone() else { return Ok(()) };
        let client = client_list::started_by(&self.service.owners, &launch).last().copied();
        let launched = now() - launch.time;
        let member = &mut self.members[index];
        let is_gone = match (client, member.client) {
            (Some(client), _) => {
                member.client = Some(client);
                false
            }
            (None, Some(_)) => true,
            (None, None) => launched >= seconds(START).as_secs_f64(),
        };
        if client.is_none() && !is_gone {
            return Ok(());
        }
        let Some(presence) = self.ask(index)? else {
            // Nobody knows where the account is, but without a client it is nowhere.
            let member = &mut self.members[index];
            if is_gone {
                member.stage = member.miss(Stage::Closed);
            }
            return Ok(());
        };
        // The clock of the computer can be set back.
        let age = client.map_or(launched, |client| now() - client.started()).max(0.0);
        let age = if cfg!(test) { age * 400.0 } else { age };
        let place_id = self.place_id.clone();
        let member = &mut self.members[index];
        member.stage = if is_gone && presence.game_id.as_deref() != Some(server) {
            member.miss(Stage::Closed)
        } else {
            member.judge(&presence, age, &place_id, server)
        };
        match member.stage {
            Stage::Loading => {}
            stage => say!("[INFO] same_server {}: {}", member.name, stage.name()),
        }
        Ok(())
    }

    /// Asks Roblox where an account is, with its own cookie. Nothing without an answer.
    fn ask(&mut self, index: usize) -> Result<Option<Presence>, Stopped> {
        if let Some(next) = self.question
            && self.stop.wait(next.saturating_duration_since(Instant::now()))
        {
            return Err(Stopped);
        }
        self.wait(0.0)?;
        let cookie = self.cookie(&self.members[index].name);
        let member = &mut self.members[index];
        if member.user_id.is_none() {
            let saved = self.service.store.get(&member.name).and_then(|account| account.user_id.parse().ok());
            member.user_id = saved.or_else(|| api::authenticated_user(&cookie).map(|user| user.id));
        }
        self.question = Some(Instant::now() + seconds(QUESTION));
        let Some(user_id) = member.user_id.filter(|_| !cookie.is_empty()) else { return Ok(None) };
        match api::presence(user_id, &cookie) {
            Ok(presence) => {
                member.last = Some(presence.game_id.clone());
                Ok(Some(presence))
            }
            Err(problem) => {
                if let Unanswered::Limited(wait) = problem {
                    let wait = wait.map_or(15.0, |wait| wait.as_secs_f64().clamp(5.0, 300.0));
                    say!("[WARNING] same_server: Roblox is limiting the checks, the next one is in {wait:.0}s.");
                    self.question = Some(Instant::now() + seconds(wait));
                }
                Ok(None)
            }
        }
    }

    /// What is told at the end. `reason` is why it does not go on.
    fn result(&self, reason: Option<Failure>) -> Result<(), End> {
        let left: Vec<&Member> = self.members.iter().filter(|member| member.stage != Stage::Together).collect();
        if left.is_empty() {
            return Ok(());
        }
        let count = self.members.len();
        let mut text = format!("{} of {count} accounts are in the same server", count - left.len());
        text += &match self.attempt {
            1 => ".".to_owned(),
            attempt => format!(", they were sent {attempt} times."),
        };
        let mut lines: Vec<String> = Vec::new();
        if let Some(reason) = reason {
            text += &format!(" {}", reason.message);
            lines.push(format!("{} {}", reason.code, reason.detail).trim().to_owned());
        }
        lines.extend(left.iter().map(|member| {
            let problem = if member.stage == Stage::Failed || member.launch.is_none() { &*member.problem } else { "" };
            format!("{}: {}", member.name, if problem.is_empty() { member.stage.name() } else { problem })
        }));
        Err(End::Failed(Failure::new(NOT_TOGETHER, "Not All Accounts Are Together", text).detail(lines.join("\n"))))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::thread;

    use serde_json::json;

    use super::*;
    use crate::net::testing::{reply, reply_with, set};
    use crate::platform::fake::World;

    struct Setup {
        service: Arc<SameServer>,
        world: World,
        _folder: tempfile::TempDir,
    }

    /// Accounts `A`, `B` and `C`, and a Roblox that starts.
    fn setup() -> Setup {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        world.install_roblox(100);
        let store = crate::accounts::store::testing::store(folder.path());
        let settings = Settings::new(folder.path());
        settings.save("launch_delay_seconds", 0).unwrap();
        let launcher = Arc::new(LaunchService::new(store.clone(), settings.clone()));
        let owners = Arc::new(Owners::new(store.clone()));
        let service = Arc::new(SameServer::new(store, settings, launcher, owners, || {}));
        Setup { service, world, _folder: folder }
    }

    /// The ticket of a launch is the name of the account.
    fn launches(world: &World) -> Vec<(String, String)> {
        let between = |link: &str, start: &str, end: char| {
            let rest = link.split_once(start).unwrap().1;
            rest.split(end).next().unwrap().to_owned()
        };
        let links = world.links();
        links.iter().map(|link| (between(link, "gameinfo:", '+'), between(link, "gameId=", '+'))).collect()
    }

    fn sent(world: &World) -> Vec<String> {
        launches(world).into_iter().map(|(name, server)| format!("{name} {server}")).collect()
    }

    /// Plays Roblox with the servers `s1`, `s2` and `s3`. `place` says where an account is after so many launches:
    /// the server it was sent to goes in, nothing comes out while it is in no game. `full` has no room any more.
    fn play(full: &'static [&'static str], place: fn(&str, usize, &str) -> Option<String>) {
        use crate::platform::fake::links;
        let asked: Rc<RefCell<HashMap<String, usize>>> = Rc::default();
        set(move |request| {
            let cookie =
                |name: &str| request.headers.iter().any(|(_, value)| *value == format!(".ROBLOSECURITY={name}"));
            let account = ["A", "B", "C"].into_iter().find(|name| cookie(name)).unwrap_or_default();
            let has_token = request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("x-csrf-token"));
            if request.url.contains("/servers/Public") {
                let server = |id: &str| json!({"id": id, "playing": 1, "maxPlayers": 9});
                return reply(200, &json!({"data": [server("s1"), server("s2"), server("s3")]}).to_string());
            }
            if !has_token {
                return reply_with(403, "x-csrf-token", "t");
            }
            if request.url.contains("authentication-ticket") {
                return reply_with(200, "rbx-authentication-ticket", account);
            }
            let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
            if request.url.contains("join-game-instance") {
                let is_full = full.contains(&body["gameId"].as_str().unwrap());
                let script = json!({"UdmuxEndpoints": [{"Address": "128.116.1.1"}]});
                let yes = json!({"status": 2, "joinScript": script});
                return reply(200, &if is_full { json!({"status": 22, "message": "full"}) } else { yes }.to_string());
            }
            *asked.borrow_mut().entry(account.to_owned()).or_default() += 1;
            let own: Vec<String> =
                links().into_iter().filter(|link| link.contains(&format!("gameinfo:{account}+"))).collect();
            let server =
                own.last().map(|link| link.split_once("gameId=").unwrap().1.split('+').next().unwrap().to_owned());
            let game = place(account, own.len(), server.as_deref().unwrap_or_default());
            let presence = match game {
                Some(game) => json!({"userPresenceType": 2, "placeId": 10, "rootPlaceId": 10, "gameId": game}),
                None => json!({"userPresenceType": 1}),
            };
            reply(200, &json!({"userPresences": [presence]}).to_string())
        });
    }

    fn run(setup: &Setup) -> Outcome {
        setup.service.run(&["A", "B", "C"].map(str::to_owned), "10", Choose::Emptiest)
    }

    fn where_sent(server: &str) -> Option<String> {
        (!server.is_empty()).then(|| server.to_owned())
    }

    #[test]
    fn accounts_that_arrive_are_left_alone() {
        let setup = setup();
        play(&[], |_, _, server| where_sent(server));
        run(&setup).unwrap();
        assert_eq!(sent(&setup.world), ["A s1", "B s1", "C s1"]);
        assert!(setup.world.ended().is_empty());
        let progress = setup.service.progress().unwrap();
        assert_eq!((progress.together(), progress.is_running()), (3, false));
        assert!(
            !setup.service.is_running() && !setup.service.launcher.is_busy() && !setup.service.launcher.is_held("A")
        );
    }

    #[test]
    fn who_is_somewhere_else_is_sent_again() {
        let setup = setup();
        play(&[], |name, launches, server| match (name, launches) {
            ("B", 1) => Some("other".into()),
            _ => where_sent(server),
        });
        run(&setup).unwrap();
        assert_eq!(sent(&setup.world), ["A s1", "B s1", "C s1", "B s1"]);
        // Only the client of this account was closed.
        assert_eq!(setup.world.ended(), [101]);
    }

    #[test]
    fn all_of_them_go_to_another_server_without_room() {
        let setup = setup();
        play(&["s1"], |name, _, server| match (name, server) {
            ("C", "s1") => Some("other".into()),
            _ => where_sent(server),
        });
        run(&setup).unwrap();
        assert_eq!(sent(&setup.world), ["A s1", "B s1", "C s1", "A s2", "B s2", "C s2"]);
        assert_eq!(setup.world.ended(), [100, 101, 102]);
    }

    #[test]
    fn the_tries_are_limited() {
        let setup = setup();
        setup.service.settings.save(TRIES, 3).unwrap();
        play(&[], |name, launches, server| match name {
            "C" if launches > 0 => Some(format!("other {launches}")),
            _ => where_sent(server),
        });
        let failure = run(&setup).unwrap_err();
        // The same server twice, although Roblox says there is room, and then another one.
        assert_eq!(sent(&setup.world), ["A s1", "B s1", "C s1", "C s1", "A s2", "B s2", "C s2"]);
        assert_eq!((failure.code.as_str(), failure.detail.as_str()), ("NOT_TOGETHER", "C: Other server"));
        assert!(failure.message.starts_with("2 of 3 accounts"), "{}", failure.message);
        assert!(failure.message.contains("3 times"));
    }

    #[test]
    fn a_game_that_loads_is_not_apart() {
        let place = |server: Option<&str>| Presence {
            online: true,
            in_game: server.is_some(),
            place_id: Some(10),
            root_place_id: Some(10),
            game_id: server.map(str::to_owned),
            last_location: String::new(),
        };
        let judge = |member: &mut Member, server: Option<&str>, age: f64| member.judge(&place(server), age, "10", "s1");
        let mut member = Member::new("A");
        // Without a game it loads, and an account nobody could ask before can still show the old one.
        for (server, age, stage) in [
            (None, 5.0, Stage::Loading),
            (None, 170.0, Stage::Loading),
            (Some("old"), 80.0, Stage::Loading),
            (Some("old"), 91.0, Stage::Loading),
            (Some("old"), 96.0, Stage::Elsewhere),
            (Some("s1"), 1.0, Stage::Together),
            (None, 181.0, Stage::Stuck),
        ] {
            assert_eq!(judge(&mut member, server, age), stage, "{server:?} {age}");
        }
        // What was there before the launch is old, everything else is new and counts at the second look.
        let mut member = Member { before: Some(Some("old".into())), ..Member::new("A") };
        assert_eq!(judge(&mut member, Some("old"), 30.0), Stage::Loading);
        assert_eq!(judge(&mut member, Some("new"), 30.0), Stage::Loading);
        assert_eq!(judge(&mut member, Some("new"), 35.0), Stage::Elsewhere);
        // The game has moved it to another of its places.
        let moved = Presence { place_id: Some(11), ..place(Some("match")) };
        assert_eq!(member.judge(&moved, 30.0, "10", "s1"), Stage::Together);
        let hidden = Presence { game_id: None, ..place(Some("x")) };
        assert_eq!(member.judge(&hidden, 181.0, "10", "s1"), Stage::Unknown);
    }

    #[test]
    fn nobody_is_sent_again_without_an_answer() {
        let setup = setup();
        play(&[], |_, _, server| where_sent(server));
        // The ticket works, the presence of everybody is refused.
        set(|request| {
            let has_token = request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("x-csrf-token"));
            match &request.url {
                url if url.contains("presence") => reply(500, ""),
                url if url.contains("/servers/") => reply(200, r#"{"data":[{"id":"s1","playing":1,"maxPlayers":9}]}"#),
                _ if has_token => reply_with(200, "rbx-authentication-ticket", "A"),
                _ => reply_with(403, "x-csrf-token", "t"),
            }
        });
        let failure = run(&setup).unwrap_err();
        assert_eq!(setup.world.links().len(), 3);
        assert!(setup.world.ended().is_empty());
        assert_eq!(failure.detail.matches(Stage::Unknown.name()).count(), 3);
    }

    #[test]
    fn a_closed_client_is_started_again_and_a_bad_cookie_is_not() {
        let setup = setup();
        let record = json!({"cookie": "", "user_id": 33});
        setup.service.store.insert("C", record.as_object().unwrap().clone(), true).unwrap();
        play(&[], |name, launches, server| match (name, launches) {
            ("B", 1) => {
                // It was seen once and ends then.
                let _ = crate::platform::fake::kill_process(101);
                None
            }
            _ => where_sent(server),
        });
        let failure = run(&setup).unwrap_err();
        assert_eq!(sent(&setup.world), ["A s1", "B s1", "B s1"]);
        assert!(failure.detail.starts_with("C: COOKIE_MISSING"), "{}", failure.detail);
    }

    #[test]
    fn a_run_can_be_stopped() {
        let setup = setup();
        let service = setup.service.clone();
        let stopper = thread::spawn(move || {
            while service.progress().is_none_or(|progress| progress.doing != Doing::Checking) {
                thread::yield_now();
            }
            assert!(service.launcher.is_held("A") && service.launcher.is_busy());
            // What "Stop Launching" does.
            assert!(service.launcher.stop_batches());
        });
        play(&[], |_, _, _| None);
        run(&setup).unwrap();
        stopper.join().unwrap();
        assert_eq!(setup.world.links().len(), 3);
        assert!(setup.world.ended().is_empty(), "the clients stay open");
        assert_eq!(
            setup.service.progress().unwrap().doing,
            Doing::Ended("Stopped. Clients that are open stay open.".into())
        );
    }

    #[test]
    fn a_game_can_move_everybody_to_one_server() {
        let setup = setup();
        play(&[], |_, launches, _| (launches > 0).then(|| "match".into()));
        run(&setup).unwrap();
        assert_eq!(setup.world.links().len(), 3);
    }
}
