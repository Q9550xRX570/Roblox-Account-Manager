//! Lets several Roblox clients run at the same time.
//!
//! A client that starts looks for objects with known names to find out whether Roblox
//! already runs. The default method takes these names before any client can. The other one
//! uses Handle64, a tool from Microsoft, to close them in every client that was started.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use zip::ZipArchive;

use super::launching::LaunchService;
use crate::core::{Failure, Outcome, Settings, Stop};
use crate::net::Request;
use crate::platform::process::{Identity, roblox_clients, roblox_is_running};
use crate::platform::security::{FileLock, NamedMutex, TrustedProgram, is_admin, signer_of};
use crate::say;

/// Whether the user wants it.
pub const ENABLED: &str = "multi_roblox_enabled";
const METHOD: &str = "multi_roblox_method";
const NAMES: [&str; 3] = ["ROBLOX_SingletonEvent", "ROBLOX_singletonEvent", "ROBLOX_singletonMutex"];
/// Clients keep the account that played last in these files. When they share them, one
/// client can continue with the account of another one.
const SHARED_FILES: [&str; 2] = ["RobloxCookies.dat", "appStorage.json"];

const TOOL: &str = "handle64.exe";
const TOOL_PAGE: &str = "https://download.sysinternals.com/files/Handle.zip";
const TOOL_SIGNER: &str = "Microsoft Corporation";
const TOOL_LIMIT: Duration = Duration::from_secs(5);

/// How often a client is looked at before it is certain that it does not have the names.
/// New clients create them a moment after their start.
const LOOKS: u32 = 15;
const LOOKS_AT_OLD_CLIENTS: u32 = 2;
const PAUSE: Duration = Duration::from_millis(200);
/// How often it is tried again while something is in the way.
const RETRY: Duration = Duration::from_secs(1);
/// How long a launch waits until the clients before it are ready.
const LONGEST_WAIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Default,
    Handle64,
}

impl Method {
    pub fn load(settings: &Settings) -> Self {
        if settings.text(METHOD) == "handle64" { Self::Handle64 } else { Self::Default }
    }

    /// The setting and its value.
    pub fn setting(self) -> (&'static str, &'static str) {
        (METHOD, if self == Self::Handle64 { "handle64" } else { "default" })
    }

    pub fn name(self) -> &'static str {
        if self == Self::Handle64 { "Handle64" } else { "Default" }
    }
}

/// Why Multi Roblox did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    LaunchInProgress,
    NeedsAdmin,
    ToolMissing,
    ToolUnsigned,
    RobloxIsRunning,
    FilesInUse,
    NoMutex,
    Other(String),
}

impl Refusal {
    /// Whether it can work later without the user changing anything in this program.
    pub fn passes(&self) -> bool {
        matches!(self, Self::LaunchInProgress | Self::RobloxIsRunning | Self::FilesInUse)
    }

    pub fn message(&self) -> String {
        match self {
            Self::LaunchInProgress => {
                "A Roblox launch is still in progress. Wait for it to finish, then try enabling Multi Roblox again."
            }
            Self::NeedsAdmin => "Handle64 mode requires administrator privileges.",
            Self::ToolMissing => "Handle64 was not found. Download Handle64 before enabling this mode.",
            Self::ToolUnsigned => {
                "The Handle64 file is not signed by Microsoft, so it was not run with administrator rights. \
                 Delete it and download Handle64 again."
            }
            Self::RobloxIsRunning => {
                "Roblox is still running. Close all Roblox clients before enabling Multi Roblox."
            }
            Self::FilesInUse => {
                "The shared Roblox login data could not be protected. Close all Roblox clients and try again. \
                 See the Console for details."
            }
            Self::NoMutex => {
                "Windows could not create the Roblox singleton mutex. \
                 Check the console for the Windows error code."
            }
            Self::Other(problem) => return format!("Multi Roblox could not be started.\n\n{problem}"),
        }
        .to_owned()
    }
}

/// Keeps clients away from the files they would share.
struct Files {
    folder: PathBuf,
    locks: HashMap<&'static str, FileLock>,
}

impl Files {
    /// Locks what is free. Returns the names of the others.
    fn lock(&mut self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        for name in SHARED_FILES {
            if self.locks.contains_key(name) {
                continue;
            }
            match FileLock::new(&self.folder.join(name)) {
                Ok(lock) => {
                    let what = if name == SHARED_FILES[0] { "cookie store" } else { "account context" };
                    say!("[Multi Roblox] Shared Roblox {what} protected.");
                    self.locks.insert(name, lock);
                }
                Err(_) => missing.push(name),
            }
        }
        missing
    }

    fn is_complete(&self) -> bool {
        self.locks.len() == SHARED_FILES.len()
    }
}

/// One time Multi Roblox runs.
struct Session {
    method: Method,
    stop: Stop,
    /// Clients that no longer have the names.
    ready: Mutex<HashSet<Identity>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct MultiRoblox {
    /// Places where Handle64 can be.
    tools: Vec<PathBuf>,
    storage: PathBuf,
    active: Mutex<Option<(Arc<Session>, JoinHandle<()>)>>,
    /// What starts as soon as nothing is in the way.
    waiting: Mutex<Option<Method>>,
}

impl MultiRoblox {
    /// `storage` is the folder of the files clients share.
    pub fn new(data_dir: PathBuf, app_dir: PathBuf, storage: PathBuf) -> Self {
        let tools = vec![data_dir.join(TOOL), app_dir.join(TOOL), app_dir.join("handle").join(TOOL)];
        Self { tools, storage, active: Mutex::default(), waiting: Mutex::default() }
    }

    pub fn tool(&self) -> Option<&PathBuf> {
        self.tools.iter().find(|path| path.exists())
    }

    pub fn running(&self) -> Option<Method> {
        let active = lock(&self.active);
        active.as_ref().filter(|(session, _)| !session.stop.is_stopped()).map(|(session, _)| session.method)
    }

    pub fn start(&self, method: Method, launches: &LaunchService) -> Result<(), Refusal> {
        // The change concerns every client that starts from now on.
        let _pause = launches.pause().ok_or(Refusal::LaunchInProgress)?;
        // A launch can have started it in the meantime.
        if self.running() == Some(method) { Ok(()) } else { self.begin(method) }
    }

    /// Like [`Self::start`], but waits for everything that passes. `report` is told what is in the
    /// way whenever that changes. Returns nothing when `stop` ended the waiting.
    pub fn start_when_possible(
        &self,
        method: Method,
        launches: &LaunchService,
        stop: &Stop,
        report: impl Fn(Refusal),
    ) -> Option<Result<(), Refusal>> {
        *lock(&self.waiting) = Some(method);
        let mut reported = None;
        let result = loop {
            if stop.is_stopped() {
                break None;
            }
            // Only the first try and the ones that can work write to the console.
            let obstacle = if reported.is_some() { self.obstacle(method) } else { None };
            let result = obstacle.map_or_else(|| self.start(method, launches), Err);
            match result {
                Err(refusal) if refusal.passes() => {
                    if reported.as_ref() != Some(&refusal) {
                        reported = Some(refusal.clone());
                        report(refusal);
                    }
                    stop.wait(RETRY);
                }
                result => break Some(result),
            }
        };
        *lock(&self.waiting) = None;
        result
    }

    /// What would keep a start from working right now.
    fn obstacle(&self, method: Method) -> Option<Refusal> {
        let is_running = roblox_is_running();
        if self.running() == Some(method) || method == Method::Handle64 && is_running {
            return None;
        }
        if is_running {
            return Some(Refusal::RobloxIsRunning);
        }
        let is_free = SHARED_FILES.iter().all(|name| FileLock::new(&self.storage.join(name)).is_ok());
        (!is_free).then_some(Refusal::FilesInUse)
    }

    /// No client may be started meanwhile.
    fn begin(&self, method: Method) -> Result<(), Refusal> {
        self.stop();
        let mut files = Files { folder: self.storage.clone(), locks: HashMap::new() };
        let session = Arc::new(Session { method, stop: Stop::new(), ready: Mutex::default() });
        let (sender, started) = channel();
        let worker = session.clone();
        let work: Box<dyn FnOnce() + Send> = if method == Method::Default {
            if roblox_is_running() {
                say!("[Multi Roblox] Roblox is already running, close it before enabling default mode.");
                return Err(Refusal::RobloxIsRunning);
            }
            Box::new(move || worker.hold_names(files, &sender))
        } else {
            let tool = self.trusted_tool()?;
            let missing = files.lock();
            if !missing.is_empty() && !roblox_is_running() {
                let names = missing.join(", ");
                say!("[Multi Roblox] Could not protect the shared login data: {names}");
                return Err(Refusal::FilesInUse);
            }
            if !missing.is_empty() {
                let names = missing.join(", ");
                say!("[Multi Roblox] Roblox is open and using {names}. It will be protected as soon as it is free.");
            }
            Box::new(move || {
                let _ = sender.send(Ok(()));
                worker.watch_clients(&tool, files);
            })
        };
        let thread = thread::Builder::new()
            .name("multi roblox".into())
            .spawn(work)
            .map_err(|error| Refusal::Other(error.to_string()))?;
        started.recv().unwrap_or(Err(Refusal::NoMutex))?;
        *lock(&self.active) = Some((session, thread));
        let mode = method.setting().1;
        say!("[Multi Roblox] Started ({mode} mode)");
        Ok(())
    }

    /// Also waits until everything is given back.
    pub fn stop(&self) {
        let Some((session, thread)) = lock(&self.active).take() else { return };
        session.stop.stop();
        let _ = thread.join();
        if session.method == Method::Handle64 {
            say!("[Multi Roblox] Handle64 monitor stopped.");
        }
        say!("[Multi Roblox] Stopped.");
    }

    fn trusted_tool(&self) -> Result<TrustedProgram, Refusal> {
        if !is_admin() {
            say!("[Multi Roblox] handle64 mode requires admin. Not running as admin.");
            return Err(Refusal::NeedsAdmin);
        }
        let Some(path) = self.tool() else {
            say!("[Multi Roblox] handle64.exe not found. Download it first.");
            return Err(Refusal::ToolMissing);
        };
        TrustedProgram::copy(path, TOOL_SIGNER).map_err(|error| {
            say!("[Multi Roblox] Handle64 will not be run with administrator rights: {error}");
            Refusal::ToolUnsigned
        })
    }

    /// The last chance before the next client: later its start would be in the way.
    fn start_before_launch(&self) {
        let waiting = *lock(&self.waiting);
        let Some(method) = waiting.filter(|method| self.running() != Some(*method)) else { return };
        let result = self.obstacle(method).map_or_else(|| self.begin(method), Err);
        if result.is_err() {
            say!("[WARNING] Multi Roblox is not active yet. This launch can close the client that is open.");
        }
    }

    /// Lets a launch wait until the clients before it are ready.
    pub fn wait_for_turn(&self) -> Outcome {
        self.start_before_launch();
        let session = lock(&self.active).as_ref().map(|(session, _)| session.clone());
        let Some(session) = session else { return Ok(()) };
        let refuse = |code: &str, message: &str| {
            Failure::new(code, "Roblox Launch Was Not Sent", message).retryable()
        };
        let start = Instant::now();
        while !session.stop.is_stopped() {
            if session.method == Method::Default || session.is_ready() {
                return Ok(());
            }
            if start.elapsed() >= LONGEST_WAIT {
                return Err(refuse(
                    "MULTI_ROBLOX_NOT_READY",
                    "Handle64 has not cleared the running clients. No new launch was sent. \
                     Check the Console and restart Multi Roblox before trying again.",
                ));
            }
            session.stop.wait(PAUSE);
        }
        Err(refuse("MULTI_ROBLOX_STOPPED", "Multi Roblox stopped before the launch was sent."))
    }

    /// Gets Handle64 from Microsoft. Returns whether it worked.
    pub fn download_tool(&self) -> bool {
        match self.try_download() {
            Ok(true) => say!("[Multi Roblox] handle64.exe downloaded to {}", self.tools[0].display()),
            Ok(false) => {
                say!("[Multi Roblox] The downloaded Handle64 is not signed by Microsoft and was discarded.");
                return false;
            }
            Err(error) => {
                say!("[Multi Roblox] Download failed: {error}");
                return false;
            }
        }
        true
    }

    fn try_download(&self) -> io::Result<bool> {
        let reply = Request::get(TOOL_PAGE).timeout(60).send().map_err(io::Error::other)?;
        if !reply.ok() {
            return Err(io::Error::other(format!("the server answered {}", reply.status)));
        }
        let mut bytes = Vec::new();
        let mut archive = ZipArchive::new(Cursor::new(reply.body)).map_err(io::Error::other)?;
        archive.by_name(TOOL).map_err(io::Error::other)?.take(64 << 20).read_to_end(&mut bytes)?;
        let path = &self.tools[0];
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let unchecked = path.with_extension("download");
        fs::write(&unchecked, bytes)?;
        let signed = signer_of(&unchecked).as_deref() == Some(TOOL_SIGNER);
        let result = if signed { fs::rename(&unchecked, path) } else { Ok(()) };
        if !signed || result.is_err() {
            let _ = fs::remove_file(&unchecked);
        }
        result.map(|()| signed)
    }
}

impl Drop for MultiRoblox {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Session {
    /// The default method. A mutex belongs to the thread that created it, so this one
    /// stays until Multi Roblox is turned off.
    fn hold_names(&self, mut files: Files, started: &Sender<Result<(), Refusal>>) {
        let mut mutexes = Vec::new();
        let mut failed = Vec::new();
        for name in NAMES {
            match NamedMutex::create(name) {
                Ok(mutex) => {
                    let state = if mutex.owned { "created and owned" } else { "already exists" };
                    say!("[Multi Roblox] Mutex {state}: {name}");
                    mutexes.push((name, mutex));
                }
                Err(error) => {
                    say!("[Multi Roblox] Failed to create mutex {name}: {error}");
                    failed.push(name);
                }
            }
        }
        if mutexes.is_empty() {
            say!("[Multi Roblox] No compatible singleton mutex was created.");
            let _ = started.send(Err(Refusal::NoMutex));
            return;
        }
        if !failed.is_empty() {
            let names = failed.join(", ");
            say!("[Multi Roblox] Continuing with compatible mutexes. Failed names: {names}");
        }
        // A client that started a moment ago can have been faster.
        if roblox_is_running() {
            say!("[Multi Roblox] Roblox was started at the same moment.");
            drop(mutexes);
            let _ = started.send(Err(Refusal::RobloxIsRunning));
            return;
        }
        let missing = files.lock();
        if !missing.is_empty() {
            let names = missing.join(", ");
            say!("[Multi Roblox] Could not protect the shared login data: {names}");
            drop((mutexes, files));
            let _ = started.send(Err(Refusal::FilesInUse));
            return;
        }
        let _ = started.send(Ok(()));
        while !self.stop.wait(Duration::from_secs(3600)) {}
        drop(files);
        for (name, mutex) in mutexes {
            let owned = mutex.owned;
            drop(mutex);
            if owned {
                say!("[Multi Roblox] Mutex released: {name}");
            } else {
                say!("[Multi Roblox] Mutex handle closed without releasing ownership: {name}");
            }
        }
    }

    /// Whether every client is without the names.
    fn is_ready(&self) -> bool {
        let clients = roblox_clients();
        let ready = lock(&self.ready);
        clients.values().all(|client| ready.contains(client))
    }

    /// The Handle64 method: clears each client as soon as it appears.
    fn watch_clients(&self, tool: &TrustedProgram, mut files: Files) {
        let old: HashSet<Identity> = roblox_clients().into_values().collect();
        thread::scope(|scope| {
            let (sender, results): (Sender<(Identity, bool)>, Receiver<_>) = channel();
            let mut known = BTreeSet::new();
            let mut busy = HashSet::new();
            // How often it did not work and when to try again.
            let mut failures: HashMap<Identity, (u32, Instant)> = HashMap::new();
            while !self.stop.is_stopped() {
                if !files.is_complete() && files.lock().is_empty() {
                    say!("[Multi Roblox] Shared Roblox login data is now protected.");
                }
                let clients: BTreeSet<Identity> = roblox_clients().into_values().collect();
                for client in clients.difference(&known) {
                    say!("[Multi Roblox] Detected Roblox process PID:{}", client.pid);
                }
                for (client, failed) in results.try_iter() {
                    busy.remove(&client);
                    if failed {
                        let count = failures.get(&client).map_or(0, |(count, _)| *count);
                        let pause = Duration::from_secs(1 << count.min(3));
                        failures.insert(client, (count + 1, Instant::now() + pause));
                    }
                }
                failures.retain(|client, _| clients.contains(client));
                let ready = {
                    let mut ready = lock(&self.ready);
                    ready.retain(|client| clients.contains(client));
                    ready.clone()
                };
                for client in &clients {
                    let waits = failures.get(client).is_some_and(|(_, until)| *until > Instant::now());
                    if waits || ready.contains(client) || !busy.insert(*client) {
                        continue;
                    }
                    let (client, sender) = (*client, sender.clone());
                    let looks = if old.contains(&client) { LOOKS_AT_OLD_CLIENTS } else { LOOKS };
                    let work = move || {
                        let result = self.clear(tool, client, looks);
                        if result == Some(true) {
                            lock(&self.ready).insert(client);
                        }
                        let _ = sender.send((client, result == Some(false)));
                    };
                    let name = format!("clear {}", client.pid);
                    if let Err(error) = thread::Builder::new().name(name).spawn_scoped(scope, work) {
                        say!("[Multi Roblox] Handle64 monitor error: {error}");
                        busy.remove(&client);
                    }
                }
                known = clients;
                self.stop.wait(Duration::from_millis(if busy.is_empty() { 500 } else { 150 }));
            }
        });
    }

    /// Closes the names in one client. Returns whether it worked, or nothing when the
    /// client or Multi Roblox ended.
    fn clear(&self, tool: &TrustedProgram, client: Identity, looks: u32) -> Option<bool> {
        let pid = client.pid;
        let (mut done, mut tries, mut failed) = (0, 0, 0);
        let mut seen = false;
        while done < looks && tries < looks + 8 {
            if self.stop.is_stopped() || roblox_clients().get(&pid) != Some(&client) {
                return None;
            }
            tries += 1;
            let handles = match find_names(tool, pid) {
                Ok(handles) => handles,
                Err(problem) => {
                    failed += 1;
                    if failed == 1 {
                        say!("[Multi Roblox] Handle64 query failed for PID:{pid} {problem}");
                    }
                    self.stop.wait(PAUSE * (1 << (failed - 1).min(2)));
                    continue;
                }
            };
            failed = 0;
            done += 1;
            if handles.is_empty() {
                if done >= looks {
                    say!("[Multi Roblox] PID:{pid} has no known singleton handle and is already clear.");
                    return Some(true);
                }
                self.stop.wait(PAUSE);
                continue;
            }
            seen = true;
            if self.close(tool, pid, &handles) {
                match find_names(tool, pid) {
                    Ok(left) if left.is_empty() => {
                        say!("[Multi Roblox] Closed singleton handles for PID:{pid} (verified).");
                        return Some(true);
                    }
                    Ok(left) => {
                        let left: Vec<String> =
                            left.iter().map(|(value, name)| format!("{name}:{value}")).collect();
                        say!("[Multi Roblox] Singleton handles remain for PID:{pid}: {}", left.join(", "));
                    }
                    Err(problem) => {
                        say!("[Multi Roblox] Handle64 verification failed for PID:{pid} {problem}");
                    }
                }
            }
            self.stop.wait(PAUSE);
        }
        if seen {
            say!("[Multi Roblox] Singleton handle closure was not verified for PID:{pid}; retrying.");
        }
        Some(false)
    }

    fn close(&self, tool: &TrustedProgram, pid: u32, handles: &[(String, String)]) -> bool {
        let mut all = true;
        for (value, name) in handles {
            if self.stop.is_stopped() {
                return false;
            }
            let id = pid.to_string();
            if let Err(problem) = run(tool, &["-accepteula", "-p", &id, "-c", value, "-y"]) {
                say!("[Multi Roblox] Failed to close {name} handle for PID:{pid} {problem}");
                all = false;
            }
        }
        all
    }
}

/// Runs Handle64. A problem is described in a way that fits behind a message.
fn run(tool: &TrustedProgram, arguments: &[&str]) -> Result<String, String> {
    let (code, output) = tool.run(arguments, TOOL_LIMIT).unwrap_or_else(|error| (-1, error.to_string()));
    if code == 0 {
        return Ok(output);
    }
    let output = output.split_whitespace().collect::<Vec<_>>().join(" ");
    let start = output.char_indices().rev().nth(239).map_or(0, |(index, _)| index);
    let detail = if output.is_empty() { String::new() } else { format!(": {}", &output[start..]) };
    Err(format!("(exit {code}){detail}"))
}

/// The handles of a program that have one of the names: their value and the name.
fn find_names(tool: &TrustedProgram, pid: u32) -> Result<Vec<(String, String)>, String> {
    run(tool, &["-accepteula", "-p", &pid.to_string(), "-a"]).map(|output| parse(&output))
}

/// Reads lines like `  7F8: Mutant   \Sessions\1\BaseNamedObjects\ROBLOX_singletonMutex`.
fn parse(output: &str) -> Vec<(String, String)> {
    let mut handles: Vec<(String, String)> = Vec::new();
    for line in output.lines() {
        let name = line.trim().rsplit(|letter: char| letter == '\\' || letter.is_whitespace()).next();
        let name = name.unwrap_or_default();
        if !NAMES.iter().any(|known| known.eq_ignore_ascii_case(name)) {
            continue;
        }
        let value = line.split_whitespace().find_map(|part| {
            let number = part.split_once(':')?.0;
            let number = number.strip_prefix("0x").unwrap_or(number);
            let is_number = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_hexdigit());
            is_number.then_some(number)
        });
        if let Some(value) = value
            && !handles.iter().any(|(known, _)| known.eq_ignore_ascii_case(value))
        {
            handles.push((value.to_owned(), name.to_owned()));
        }
    }
    handles
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::accounts::store::testing::store;
    use crate::net::testing;
    use crate::platform::fake::World;

    struct Stage {
        world: World,
        launches: LaunchService,
        multi: MultiRoblox,
        folder: tempfile::TempDir,
    }

    fn stage() -> Stage {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        let launches = LaunchService::new(store(path), Settings::new(path));
        let multi = MultiRoblox::new(path.join("data"), path.join("app"), path.join("LocalStorage"));
        Stage { world: World::new(path), launches, multi, folder }
    }

    impl Stage {
        fn install_tool(&self, signer: &str) {
            fs::create_dir_all(self.folder.path().join("app/handle")).unwrap();
            fs::write(self.folder.path().join("app/handle").join(TOOL), signer).unwrap();
        }

        fn start(&self, method: Method) -> Result<(), Refusal> {
            self.multi.start(method, &self.launches)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.folder.path().join("LocalStorage").join(name)
        }
    }

    #[test]
    fn the_default_method_takes_the_names_and_gives_them_back() {
        let stage = stage();
        assert_eq!(stage.start(Method::Default), Ok(()));
        assert_eq!(stage.multi.running(), Some(Method::Default));
        assert_eq!(stage.world.mutexes(), NAMES);
        for name in SHARED_FILES {
            assert!(FileLock::new(&stage.file(name)).is_err(), "{name}");
        }
        assert!(stage.multi.wait_for_turn().is_ok());
        stage.multi.stop();
        assert_eq!(stage.multi.running(), None);
        assert!(stage.world.mutexes().is_empty());
        for name in SHARED_FILES {
            assert!(FileLock::new(&stage.file(name)).is_ok(), "{name}");
        }
    }

    #[test]
    fn problems_leave_nothing_behind() {
        let stage = stage();
        stage.world.start(7, 100.0, "");
        assert_eq!(stage.start(Method::Default), Err(Refusal::RobloxIsRunning));
        stage.world.end(7);
        let busy = FileLock::new(&stage.file(SHARED_FILES[1])).unwrap();
        assert_eq!(stage.start(Method::Default), Err(Refusal::FilesInUse));
        assert!(FileLock::new(&stage.file(SHARED_FILES[0])).is_ok());
        assert!(stage.world.mutexes().is_empty());

        assert_eq!(stage.start(Method::Handle64), Err(Refusal::NeedsAdmin));
        stage.world.make_admin();
        assert_eq!(stage.start(Method::Handle64), Err(Refusal::ToolMissing));
        stage.install_tool("Somebody");
        assert_eq!(stage.start(Method::Handle64), Err(Refusal::ToolUnsigned));
        stage.install_tool(TOOL_SIGNER);
        assert_eq!(stage.start(Method::Handle64), Err(Refusal::FilesInUse));
        assert_eq!(stage.multi.running(), None);
        drop(busy);
        let pause = stage.launches.pause();
        assert_eq!(stage.start(Method::Handle64), Err(Refusal::LaunchInProgress));
        drop(pause);
        assert_eq!(stage.start(Method::Handle64), Ok(()));
    }

    #[test]
    fn it_starts_as_soon_as_nothing_is_in_the_way() {
        let stage = stage();
        stage.world.start(7, 100.0, "");
        let stop = Stop::new();
        let reports = Mutex::new(Vec::new());
        let start = || {
            let report = |refusal| lock(&reports).push(refusal);
            stage.multi.start_when_possible(Method::Default, &stage.launches, &stop, report)
        };
        let wait_for = |count: usize| {
            let start = Instant::now();
            while lock(&reports).len() < count {
                assert!(start.elapsed() < Duration::from_secs(10));
                thread::sleep(Duration::from_millis(5));
            }
        };
        thread::scope(|scope| {
            let result = scope.spawn(start);
            wait_for(1);
            // A launch goes on without it while a client is open.
            assert!(stage.multi.wait_for_turn().is_ok());
            assert_eq!(stage.multi.running(), None);
            let busy = FileLock::new(&stage.file(SHARED_FILES[0])).unwrap();
            stage.world.end(7);
            wait_for(2);
            assert_eq!(*lock(&reports), [Refusal::RobloxIsRunning, Refusal::FilesInUse]);
            drop(busy);
            assert_eq!(result.join().unwrap(), Some(Ok(())));
        });
        assert_eq!(stage.multi.running(), Some(Method::Default));
        assert_eq!(*lock(&stage.multi.waiting), None);

        // The user does not want it any more.
        stage.multi.stop();
        stage.world.start(8, 200.0, "");
        thread::scope(|scope| {
            let result = scope.spawn(start);
            wait_for(3);
            stop.stop();
            assert_eq!(result.join().unwrap(), None);
        });
        stage.world.end(8);
        assert!(stage.multi.wait_for_turn().is_ok());
        assert_eq!(stage.multi.running(), None);
    }

    #[test]
    fn a_launch_starts_it_first() {
        let stage = stage();
        *lock(&stage.multi.waiting) = Some(Method::Default);
        let pause = stage.launches.pause();
        assert!(stage.multi.wait_for_turn().is_ok());
        assert_eq!(stage.multi.running(), Some(Method::Default));
        drop(pause);
        stage.world.start(7, 100.0, "");
        // The waiting one finds it finished, although a client runs by now.
        let result = stage.multi.start_when_possible(Method::Default, &stage.launches, &Stop::new(), |_| {});
        assert_eq!(result, Some(Ok(())));
    }

    #[test]
    fn handle64_clears_clients_before_the_next_one_starts() {
        let stage = stage();
        stage.world.make_admin();
        stage.install_tool(TOOL_SIGNER);
        stage.world.start(7, 100.0, "");
        stage.world.hold(7, "7F8", r"Mutant        \Sessions\1\BaseNamedObjects\ROBLOX_singletonMutex");
        stage.world.hold(7, "8A4", r"Event         \Sessions\1\BaseNamedObjects\ROBLOX_singletonEvent");
        stage.world.hold(7, "40", r"File          C:\Roblox\ROBLOX_singletonEvent.txt");
        // The open client still uses one of the files.
        let busy = FileLock::new(&stage.file(SHARED_FILES[1])).unwrap();
        assert_eq!(stage.start(Method::Handle64), Ok(()));
        assert!(stage.multi.wait_for_turn().is_ok());
        assert_eq!(stage.world.held(7), ["40"]);
        drop(busy);

        // A new client gets the name a moment later.
        stage.world.start(8, 200.0, "");
        thread::sleep(Duration::from_millis(50));
        stage.world.hold(8, "10c", "Event ROBLOX_SingletonEvent");
        assert!(stage.multi.wait_for_turn().is_ok());
        assert!(stage.world.held(8).is_empty());
        assert!(FileLock::new(&stage.file(SHARED_FILES[1])).is_err());

        // Waiting ends when Multi Roblox does.
        stage.world.start(9, 300.0, "");
        let failure = thread::scope(|scope| {
            let waiting = scope.spawn(|| stage.multi.wait_for_turn());
            thread::sleep(Duration::from_millis(50));
            stage.multi.stop();
            waiting.join().unwrap().unwrap_err()
        });
        assert_eq!(failure.code, "MULTI_ROBLOX_STOPPED");
    }

    #[test]
    fn other_objects_are_left_alone() {
        let output = "Nthandle v5.0 - Handle viewer\n\n  0x7F8: Mutant  \\Sessions\\1\\ROBLOX_singletonMutex \n\
             7f8: Mutant  \\Sessions\\1\\ROBLOX_singletonMutex\n  9A: Event  MY_ROBLOX_singletonEvent\n\
             RobloxPlayerBeta.exe pid: 7 Event 1C: ROBLOX_SINGLETONEVENT\n  ROBLOX_singletonMutex";
        let expected = [("7F8", "ROBLOX_singletonMutex"), ("1C", "ROBLOX_SINGLETONEVENT")];
        assert_eq!(parse(output), expected.map(|(value, name)| (value.to_owned(), name.to_owned())));
    }

    #[test]
    fn only_a_signed_tool_is_kept() {
        let archive = |text: &str| {
            let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (name, text) in [("Eula.txt", "read me"), (TOOL, text)] {
                archive.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                archive.write_all(text.as_bytes()).unwrap();
            }
            archive.finish().unwrap().into_inner()
        };
        let stage = stage();
        for (body, works) in
            [(archive("Somebody"), false), (b"no archive".to_vec(), false), (archive(TOOL_SIGNER), true)]
        {
            testing::set(move |request| {
                assert_eq!(request.url, TOOL_PAGE);
                testing::reply(200, "").map(|reply| crate::net::Reply { body: body.clone(), ..reply })
            });
            assert_eq!(stage.multi.download_tool(), works);
            assert_eq!(stage.multi.tool().is_some(), works);
            let files = fs::read_dir(stage.folder.path().join("data")).map_or(0, |files| files.count());
            assert_eq!(files, usize::from(works));
        }
    }
}
