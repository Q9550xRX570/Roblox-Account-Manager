//! Gives the windows of Roblox the name or the note of their account.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::clients::{self, Evidence, Owners};
use crate::accounts::store::AccountStore;
use crate::core::{Settings, Stop, StopGuard};
use crate::platform::process::{Identity, Running};
use crate::platform::screen;
use crate::roblox::api;
use crate::say;

const PAUSE: Duration = Duration::from_secs(5);
/// Roblox is asked again for a name it did not tell after this time.
const RETRY: Duration = Duration::from_secs(30);

pub struct Renamer {
    store: Arc<AccountStore>,
    owners: Arc<Owners>,
    settings: Settings,
    /// Ends the thread that renames.
    running: Mutex<Option<StopGuard>>,
}

/// What is known since the renamer was started.
#[derive(Default)]
struct Known {
    /// Names of users without a saved account, or when they were not found.
    names: HashMap<String, Result<String, Instant>>,
    /// Titles that were given to windows.
    titles: HashSet<String>,
    /// What the log already tells about a client.
    mapped: HashSet<Identity>,
    waiting: HashSet<Identity>,
    unsure: HashSet<Identity>,
}

impl Known {
    fn name_of(&mut self, user_id: &str) -> Option<String> {
        match self.names.get(user_id) {
            Some(Ok(name)) => return Some(name.clone()),
            Some(Err(time)) if time.elapsed() < RETRY => return None,
            _ => {}
        }
        let name = user_id.parse().ok().and_then(api::username_of);
        self.names
            .insert(user_id.to_owned(), name.clone().ok_or_else(Instant::now));
        name
    }
}

impl Renamer {
    pub fn new(store: Arc<AccountStore>, owners: Arc<Owners>, settings: Settings) -> Self {
        Self {
            store,
            owners,
            settings,
            running: Mutex::default(),
        }
    }

    pub fn start(self: &Arc<Self>) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if running.is_some() {
            return;
        }
        let stop = Stop::new();
        *running = Some(StopGuard(stop.clone()));
        let renamer = self.clone();
        let work = move || {
            let mut known = Known::default();
            loop {
                renamer.scan(&mut known, &clients::recent());
                if stop.wait(PAUSE) {
                    return say!("[INFO] Rename Roblox Windows stopped");
                }
            }
        };
        match thread::Builder::new().name("renamer".into()).spawn(work) {
            Ok(_) => say!("[INFO] Rename Roblox Windows started"),
            Err(error) => say!("[ERROR] Rename Roblox Windows could not start: {error}"),
        }
    }

    pub fn stop(&self) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    fn scan(&self, known: &mut Known, clients: &[Running]) {
        for list in [&mut known.mapped, &mut known.waiting, &mut known.unsure] {
            list.retain(|identity| clients.iter().any(|client| client.identity == *identity));
        }
        if clients.is_empty() {
            return;
        }
        let by_note = self.settings.text("rename_roblox_windows_mode") == "note";
        let accounts = self.store.accounts();
        let owners = self.owners.known(clients);
        let pids: Vec<u32> = clients.iter().map(|client| client.identity.pid).collect();
        let windows = screen::windows_of(&pids);
        for Running { identity, .. } in clients {
            let Some(owner) = owners.get(identity) else {
                continue;
            };
            let pid = identity.pid;
            let saved = accounts
                .iter()
                .find(|account| account.user_id == owner.user_id);
            if owner.evidence < Evidence::OpenLog
                && (saved.is_none() || owner.evidence == Evidence::Guess)
            {
                if known.unsure.insert(*identity) {
                    say!(
                        "[WARNING] Roblox PID {pid} identity is ambiguous, waiting for direct evidence."
                    );
                }
                continue;
            }
            known.unsure.remove(identity);
            let name = saved.map(|account| account.username.clone());
            let Some(name) = name.or_else(|| known.name_of(&owner.user_id)) else {
                continue;
            };
            if known.mapped.insert(*identity) {
                say!(
                    "[INFO] Mapped Roblox PID {pid} -> '{name}' using {}",
                    owner.evidence.describe()
                );
            }

            let title = if by_note {
                saved.map(|account| account.note.trim().to_owned())
            } else {
                Some(name)
            };
            let Some(title) = title.filter(|title| !title.is_empty()) else {
                continue;
            };
            let Some(window) = screen::main_window(&windows, pid, false) else {
                if known.waiting.insert(*identity) {
                    say!("[INFO] Roblox main window for PID {pid} ({title}) is not visible yet");
                }
                continue;
            };
            known.waiting.remove(identity);
            let current = window.title.trim();
            if current == title {
                continue;
            }
            // Without a proof only titles of Roblox and of this program are replaced.
            let own = known.titles.contains(current)
                || accounts
                    .iter()
                    .any(|account| account.username == current || account.note.trim() == current);
            if owner.evidence < Evidence::OpenLog
                && !own
                && !current.to_lowercase().contains("roblox")
            {
                continue;
            }
            if screen::set_title(window.handle, &title) && screen::title_of(window.handle) == title
            {
                say!(
                    "[INFO] Renamed Roblox main window HWND {} PID {pid} -> '{title}'",
                    window.handle
                );
                known.titles.insert(title);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::store::testing::store;
    use crate::platform::fake::World;

    #[test]
    fn windows_get_the_name_or_the_note() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let settings = Settings::new(folder.path());
        let store = store(folder.path());
        store.set_note("A", " main ").unwrap();
        let owners = Arc::new(Owners::new(store.clone()));
        let renamer = Renamer::new(store, owners, settings.clone());
        let mut known = Known::default();
        let mut scan = || renamer.scan(&mut known, &clients::running());

        world.start(1, 1000.0, "");
        world.log(1001, "a", "userid:11,");
        let window = world.window(1, "Roblox");
        scan();
        assert_eq!(screen::title_of(window), "A");
        settings.save("rename_roblox_windows_mode", "note").unwrap();
        scan();
        assert_eq!(screen::title_of(window), "main");
        // The game changes its title.
        screen::set_title(window, "Roblox");
        scan();
        assert_eq!(screen::title_of(window), "main");
        settings
            .save("rename_roblox_windows_mode", "username")
            .unwrap();
        scan();
        assert_eq!(screen::title_of(window), "A");
        // Only the time of the log tells the account, so other titles stay.
        screen::set_title(window, "Something else");
        scan();
        assert_eq!(screen::title_of(window), "Something else");
        world.keep_open(1, "a");
        scan();
        assert_eq!(screen::title_of(window), "A");
    }

    #[test]
    fn guesses_are_not_enough() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let store = store(folder.path());
        let owners = Arc::new(Owners::new(store.clone()));
        let renamer = Renamer::new(store, owners, Settings::new(folder.path()));
        world.start(1, 1000.0, "");
        world.start(2, 1001.0, "");
        world.log(1002, "b", "userid:22,");
        world.log(1003, "a", "userid:11,");
        let windows = [world.window(1, "Roblox"), world.window(2, "Roblox")];
        let mut known = Known::default();
        renamer.scan(&mut known, &clients::running());
        assert_eq!(windows.map(screen::title_of), ["Roblox", "Roblox"]);
        assert_eq!(known.unsure.len(), 2);
        // A log that a client has open is a proof.
        world.keep_open(1, "a");
        world.keep_open(2, "b");
        renamer.scan(&mut known, &clients::running());
        assert_eq!(windows.map(screen::title_of), ["A", "B"]);
        assert!(known.unsure.is_empty());
    }
}
