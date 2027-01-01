//! Hides Roblox windows, the games keep running.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::clients::{self, Owners};
use crate::accounts::store::AccountStore;
use crate::core::{Settings, Stop, StopGuard};
use crate::platform::process::Identity;
use crate::platform::screen::{self, Handle, Window};
use crate::roblox::api;
use crate::say;

const AUTO_HIDE: &str = "headless_auto_hide_accounts";
const SCAN_PAUSE: &str = "headless_scan_interval_seconds";
/// Hidden windows that show up again are hidden this fast.
const CHECK_PAUSE: Duration = Duration::from_secs(1);

/// Accounts whose windows are hidden as soon as they appear.
pub fn auto_hide(settings: &Settings) -> Vec<String> {
    let names = settings.get(AUTO_HIDE);
    let names = names.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let mut result: Vec<String> = Vec::new();
    for name in names {
        if !name.is_empty() && !result.iter().any(|known| known == name) {
            result.push(name.to_owned());
        }
    }
    result
}

/// The setting after some accounts were added or removed.
pub fn change_auto_hide(settings: &Settings, names: &[String], hide: bool) -> (&'static str, Value) {
    let mut hidden = auto_hide(settings);
    hidden.retain(|known| !names.contains(known));
    if hide {
        hidden.extend(names.iter().cloned());
    }
    hidden.sort_by_key(|name| name.to_lowercase());
    (AUTO_HIDE, json!(hidden))
}

/// Seconds between two looks for new clients.
pub fn scan_pause(settings: &Settings) -> f64 {
    settings.number(SCAN_PAUSE, 10.0, 3.0..=60.0)
}

/// A running client of a known user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub identity: Identity,
    pub user_id: String,
    pub username: String,
    pub hidden: bool,
    /// Can be the title of the window instead of the name.
    note: String,
    /// The user wanted to see it, so it is not hidden on its own again.
    kept: bool,
    /// Shown for a moment by Anti-AFK.
    paused: bool,
    /// It surely belongs to this user, see [`super::clients::Owner::is_sure`].
    sure: bool,
    /// The windows that were hidden. They stay known when their title, the note or the name changes, so
    /// they always come back.
    own: Vec<Handle>,
}

impl Client {
    fn windows(&self) -> Vec<Window> {
        let mut windows = screen::windows_of(&[self.identity.pid]);
        windows.retain(|window| {
            let title = window.title.as_str();
            let is_named = title == "Roblox" || title == self.username || !title.is_empty() && title == self.note;
            is_named || self.own.contains(&window.handle)
        });
        windows
    }

    fn remember(&mut self, window: Handle) {
        if !self.own.contains(&window) {
            self.own.push(window);
        }
    }

    fn hide(&mut self) {
        for window in self.windows() {
            screen::hide_window(window.handle);
            self.remember(window.handle);
        }
    }

    fn show(&self) {
        for window in self.windows() {
            screen::show_window(window.handle);
        }
    }
}

struct State {
    clients: Vec<Client>,
    /// In lower case.
    auto_hide: HashSet<String>,
    /// Ends the threads.
    stop: StopGuard,
}

pub struct HeadlessManager {
    store: Arc<AccountStore>,
    owners: Arc<Owners>,
    settings: Settings,
    changed: Box<dyn Fn() + Send + Sync>,
    /// Missing while the manager is off.
    state: Mutex<Option<State>>,
    /// Names of users without a saved account, by ID.
    names: Mutex<HashMap<String, String>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lower(names: &[String]) -> HashSet<String> {
    names.iter().map(|name| name.to_lowercase()).collect()
}

impl HeadlessManager {
    /// `changed` is called when [`Self::clients`] has news.
    pub fn new(
        store: Arc<AccountStore>,
        owners: Arc<Owners>,
        settings: Settings,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (state, names) = (Mutex::default(), Mutex::default());
        Self { store, owners, settings, changed: Box::new(changed), state, names }
    }

    pub fn is_on(&self) -> bool {
        lock(&self.state).is_some()
    }

    pub fn start(self: &Arc<Self>) {
        let mut state = lock(&self.state);
        if state.is_some() {
            return;
        }
        let stop = Stop::new();
        let auto_hide = lower(&auto_hide(&self.settings));
        *state = Some(State { clients: Vec::new(), auto_hide, stop: StopGuard(stop.clone()) });
        drop(state);

        let (manager, ended) = (self.clone(), stop.clone());
        let check = move || {
            while !ended.wait(CHECK_PAUSE) {
                manager.check();
            }
        };
        let manager = self.clone();
        let scan = move || {
            loop {
                manager.scan();
                if stop.wait(Duration::from_secs_f64(scan_pause(&manager.settings))) {
                    return;
                }
            }
        };
        let threads = [("headless", Box::new(check) as Box<dyn FnOnce() + Send>), ("headless-scan", Box::new(scan))];
        for (name, work) in threads {
            if let Err(error) = thread::Builder::new().name(name.into()).spawn(work) {
                say!("[ERROR] The Headless Manager could not start: {error}");
            }
        }
        say!("[INFO] Headless Manager started.");
    }

    /// Shows every hidden window again.
    pub fn stop(&self) {
        let Some(state) = lock(&self.state).take() else { return };
        state.stop.0.stop();
        for client in state.clients.iter().filter(|client| client.hidden) {
            client.show();
        }
        say!("[INFO] Headless Manager stopped, Roblox windows restored.");
    }

    /// The running clients that belong to a user, oldest first.
    pub fn clients(&self) -> Vec<Client> {
        lock(&self.state).as_ref().map(|state| state.clients.clone()).unwrap_or_default()
    }

    fn change(&self, pids: &[u32], change: impl Fn(&mut Client)) {
        if let Some(state) = lock(&self.state).as_mut() {
            let clients = state.clients.iter_mut();
            clients.filter(|client| pids.contains(&client.identity.pid)).for_each(change);
        }
    }

    pub fn set_hidden(&self, pids: &[u32], hidden: bool) {
        self.change(pids, |client| {
            (client.hidden, client.kept) = (hidden, !hidden);
            if hidden { client.hide() } else { client.show() }
        });
    }

    pub fn is_hidden(&self, pid: u32) -> bool {
        self.clients().iter().any(|client| client.identity.pid == pid && client.hidden)
    }

    /// Lets a hidden window be shown until [`Self::resume`].
    pub fn pause(&self, pid: u32) {
        self.change(&[pid], |client| client.paused = client.hidden);
    }

    pub fn resume(&self, pid: u32) {
        self.change(&[pid], |client| {
            client.paused = false;
            if client.hidden {
                client.hide();
            }
        });
    }

    /// Takes over a change of the accounts that are hidden on their own. Returns how many
    /// windows of `added` accounts were hidden now.
    pub fn set_auto_hide(self: &Arc<Self>, added: &[String]) -> usize {
        let (names, added) = (lower(&auto_hide(&self.settings)), lower(added));
        let clients = self.clients();
        let clients = clients.iter().filter(|client| client.sure && added.contains(&client.username.to_lowercase()));
        let pids: Vec<u32> = clients.map(|client| client.identity.pid).collect();
        match lock(&self.state).as_mut() {
            Some(state) => state.auto_hide = names,
            None => return 0,
        }
        self.set_hidden(&pids, true);
        if !added.is_empty() {
            // Also finds clients the last scan did not know an account for.
            let manager = self.clone();
            let _ = thread::Builder::new().name("headless-scan".into()).spawn(move || manager.scan());
        }
        pids.len()
    }

    /// Hides windows that came back.
    fn check(&self) {
        // The windows of a client can change at any time, but listing them is only worth
        // it when some are hidden.
        for client in self.clients().iter().filter(|client| client.hidden && !client.paused) {
            // Only while the manager is on and the client still has to be hidden. Otherwise a window could stay hidden
            // that was shown a moment ago.
            self.change(&[client.identity.pid], |client| {
                let visible = client.windows().into_iter().filter(|window| window.visible);
                for window in visible.filter(|_| client.hidden && !client.paused).collect::<Vec<_>>() {
                    screen::hide_window(window.handle);
                    client.remember(window.handle);
                }
            });
        }
    }

    fn name_of(&self, user_id: &str) -> Option<String> {
        if let Some(name) = lock(&self.names).get(user_id) {
            return Some(name.clone());
        }
        let name = api::username_of(user_id.parse().ok()?)?;
        lock(&self.names).insert(user_id.to_owned(), name.clone());
        Some(name)
    }

    /// Looks for new clients and hides those that should be.
    fn scan(&self) {
        let running = clients::recent();
        let owners = self.owners.known(&running);
        let accounts = self.store.accounts();
        let mut found = Vec::new();
        let mut sure = HashSet::new();
        for client in &running {
            let Some(owner) = owners.get(&client.identity) else { continue };
            let user_id = &owner.user_id;
            if owner.is_sure(client.identity) {
                sure.insert(client.identity.pid);
            }
            let saved = accounts.iter().find(|account| account.user_id == *user_id);
            let (username, note) = match saved {
                Some(account) => (account.username.clone(), account.note.trim().to_owned()),
                None => match self.name_of(user_id) {
                    Some(name) => (name, String::new()),
                    None => continue,
                },
            };
            let (identity, user_id, sure) = (client.identity, user_id.clone(), sure.contains(&client.identity.pid));
            let (hidden, kept, paused, own) = (false, false, false, Vec::new());
            found.push(Client { identity, user_id, username, note, hidden, kept, paused, sure, own });
        }

        let mut state = lock(&self.state);
        let Some(state) = state.as_mut() else { return };
        let before = std::mem::take(&mut state.clients);
        // An account can be deleted while its client goes on. Its window may be hidden, so it stays in the list.
        let mut nameless = before.clone();
        nameless.retain(|known| {
            running.iter().any(|client| client.identity == known.identity)
                && !found.iter().any(|client| client.identity == known.identity)
        });
        for mut client in found.into_iter().chain(nameless) {
            if let Some(known) = before.iter().find(|known| known.identity == client.identity) {
                (client.hidden, client.kept, client.paused) = (known.hidden, known.kept, known.paused);
                client.own.clone_from(&known.own);
            }
            let automatic = state.auto_hide.contains(&client.username.to_lowercase());
            // The client of somebody else must not disappear because of a guess.
            if automatic && !client.hidden && !client.kept && client.sure {
                client.hidden = true;
                say!("[INFO] Headless Manager auto-hid {} (PID {}).", client.username, client.identity.pid);
                client.hide();
            }
            state.clients.push(client);
        }
        if state.clients != before {
            (self.changed)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::store::testing::store;
    use crate::platform::fake::World;

    #[test]
    fn windows_are_hidden_and_shown_again() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let settings = Settings::new(folder.path());
        settings.save(AUTO_HIDE, json!(["a"])).unwrap();
        let store = store(folder.path());
        let owners = Arc::new(Owners::new(store.clone()));
        let manager = Arc::new(HeadlessManager::new(store, owners, settings.clone(), || {}));

        world.start(1, 1000.0, "");
        world.log(1001, "a", "userid:11,");
        let (own, other) = (world.window(1, "Roblox"), world.window(1, "Crash Handler"));
        manager.scan();
        assert!(manager.clients().is_empty(), "the manager is off");

        let auto_hide = lower(&auto_hide(&settings));
        *lock(&manager.state) = Some(State { clients: Vec::new(), auto_hide, stop: StopGuard::default() });
        manager.scan();
        assert!(!world.is_visible(own));
        assert!(world.is_visible(other));
        // The game shows its window again.
        screen::show_window(own);
        manager.check();
        assert!(!world.is_visible(own));

        // Anti-AFK needs the window for a moment.
        manager.pause(1);
        screen::show_window(own);
        manager.check();
        assert!(world.is_visible(own));
        manager.resume(1);
        assert!(!world.is_visible(own));

        // What the user shows by hand stays.
        manager.set_hidden(&[1], false);
        manager.scan();
        manager.check();
        assert!(world.is_visible(own));
        assert_eq!(manager.set_auto_hide(&["a".into()]), 1);
        assert!(!world.is_visible(own));
        manager.stop();
        assert!(world.is_visible(own));
        assert!(!manager.is_on());
    }

    #[test]
    fn a_guess_does_not_hide_a_window() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let store = store(folder.path());
        let owners = Arc::new(Owners::new(store.clone()));
        let manager = Arc::new(HeadlessManager::new(store, owners, Settings::new(folder.path()), || {}));
        let auto_hide = HashSet::from(["a".to_owned()]);
        *lock(&manager.state) = Some(State { clients: Vec::new(), auto_hide, stop: StopGuard::default() });
        let now = chrono::Utc::now().timestamp();
        world.start(1, now as f64 - 2.0, "");
        world.log(now - 1, "a", "userid:11,");
        let window = world.window(1, "Roblox");
        manager.scan();
        assert!(world.is_visible(window) && manager.clients().len() == 1);
        // Also not when the user turns on Auto Hide right now.
        manager.settings.save(AUTO_HIDE, json!(["A"])).unwrap();
        assert_eq!(manager.set_auto_hide(&["A".into()]), 0);
        assert!(world.is_visible(window));
        world.keep_open(1, "a");
        manager.scan();
        assert!(!world.is_visible(window));
    }

    #[test]
    fn hidden_windows_always_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let store = store(folder.path());
        store.set_note("A", "main").unwrap();
        let owners = Arc::new(Owners::new(store.clone()));
        let manager = Arc::new(HeadlessManager::new(store.clone(), owners, Settings::new(folder.path()), || {}));
        let state = State { clients: Vec::new(), auto_hide: HashSet::new(), stop: StopGuard::default() };
        *lock(&manager.state) = Some(state);
        world.start(1, 1000.0, "");
        world.log(1001, "a", "userid:11,");
        let window = world.window(1, "main");
        manager.scan();
        manager.set_hidden(&[1], true);
        assert!(!world.is_visible(window));

        // The window keeps the old note as its title.
        store.set_note("A", "other").unwrap();
        manager.scan();
        screen::show_window(window);
        manager.check();
        assert!(!world.is_visible(window));
        manager.set_hidden(&[1], false);
        assert!(world.is_visible(window));

        // Without the account nobody knows the name when Roblox does not answer.
        manager.set_hidden(&[1], true);
        store.delete("A").unwrap();
        manager.scan();
        assert_eq!(manager.clients().len(), 1);
        manager.stop();
        assert!(world.is_visible(window));

        // A client that has ended is forgotten.
        *lock(&manager.state) =
            Some(State { clients: Vec::new(), auto_hide: HashSet::new(), stop: StopGuard::default() });
        world.end(1);
        manager.scan();
        assert!(manager.clients().is_empty());
    }

    #[test]
    fn settings_are_read_like_the_original() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        assert_eq!(scan_pause(&settings), 10.0);
        settings.save(SCAN_PAUSE, 500).unwrap();
        assert_eq!(scan_pause(&settings), 60.0);
        settings.save(AUTO_HIDE, json!(["b", "", 5, "b", "C"])).unwrap();
        assert_eq!(auto_hide(&settings), ["b", "C"]);
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(change_auto_hide(&settings, &names(&["a", "C"]), true).1, json!(["a", "b", "C"]));
        assert_eq!(change_auto_hide(&settings, &names(&["b", "x"]), false).1, json!(["C"]));
    }
}
