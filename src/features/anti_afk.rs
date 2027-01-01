//! Presses a key in every Roblox window from time to time, so nobody is kicked for idling.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::clients::{self, Owners};
use super::headless::HeadlessManager;
use crate::accounts::store::AccountStore;
use crate::core::Settings;
use crate::platform::keys::Press;
use crate::platform::process::Identity;
use crate::platform::screen::{self, Handle, WindowPlacement};
use crate::say;
use serde_json::Value;

/// The last seconds before the keys are pressed are counted down.
const COUNTDOWN: u64 = 30;
/// Pause until the next try in windows where it did not work.
const RETRY: u64 = 15;
/// How often it is tried again before the usual pause.
const RETRIES: u32 = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    /// Name of the key, in lower case.
    pub key: String,
    pub press_count: u32,
    pub minutes: u64,
    pub countdown: bool,
    /// Percent.
    pub note_size: u32,
    /// Leaves all clients alone that do not surely belong to one of `accounts`.
    pub only_chosen: bool,
    pub accounts: Vec<String>,
}

impl Config {
    pub fn load(settings: &Settings) -> Self {
        let key = settings.text("anti_afk_key");
        Self {
            enabled: settings.flag("anti_afk_enabled", false),
            key: if key.is_empty() { "w".into() } else { key },
            press_count: settings.integer("anti_afk_press_count", 1, 1..=10) as u32,
            minutes: settings.integer("anti_afk_interval", 10, 1..=120) as u64,
            countdown: settings.flag("anti_afk_tooltip_enabled", true),
            note_size: settings.integer("anti_afk_tooltip_size", 100, 50..=200) as u32,
            only_chosen: settings.flag("anti_afk_only_chosen", false),
            accounts: {
                let names = settings.get("anti_afk_accounts");
                let names = names.as_ref().and_then(Value::as_array).into_iter().flatten();
                names.filter_map(Value::as_str).map(str::to_owned).collect()
            },
        }
    }

    pub fn save(&self, settings: &Settings) {
        let values = [
            ("anti_afk_key", self.key.clone().into()),
            ("anti_afk_press_count", self.press_count.into()),
            ("anti_afk_interval", self.minutes.into()),
            ("anti_afk_tooltip_enabled", self.countdown.into()),
            ("anti_afk_tooltip_size", self.note_size.into()),
            ("anti_afk_only_chosen", self.only_chosen.into()),
            ("anti_afk_accounts", self.accounts.clone().into()),
            ("anti_afk_enabled", Value::from(self.enabled)),
        ];
        for (key, value) in values {
            if let Err(error) = settings.save(key, value) {
                say!("[WARNING] The settings could not be saved: {error}");
            }
        }
    }
}

/// Ends the worker or its pause.
#[derive(Default)]
struct Signal {
    state: Mutex<Wanted>,
    changed: Condvar,
}

#[derive(Default)]
struct Wanted {
    stop: bool,
    now: bool,
}

/// Why a pause ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Woken {
    Stopped,
    /// The user does not want to wait.
    Now,
    Time,
}

struct Stopped;

impl Signal {
    fn set(&self, change: impl FnOnce(&mut Wanted)) {
        change(&mut lock(&self.state));
        self.changed.notify_all();
    }

    fn wait(&self, time: Duration) -> Woken {
        let state = self.changed.wait_timeout_while(lock(&self.state), time, |state| !state.stop && !state.now);
        let mut state = state.unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        if state.stop {
            Woken::Stopped
        } else if std::mem::take(&mut state.now) {
            Woken::Now
        } else {
            Woken::Time
        }
    }

    fn is_stopped(&self) -> bool {
        lock(&self.state).stop
    }

    /// Waits without looking at [`Woken::Now`].
    fn pause(&self, milliseconds: u64) -> Result<(), Stopped> {
        let time = Duration::from_millis(milliseconds);
        let state = self.changed.wait_timeout_while(lock(&self.state), time, |state| !state.stop);
        if state.unwrap_or_else(|poisoned| poisoned.into_inner()).0.stop { Err(Stopped) } else { Ok(()) }
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct AntiAfk {
    store: Arc<AccountStore>,
    owners: Arc<Owners>,
    headless: Arc<HeadlessManager>,
    /// Shows the countdown.
    note: Arc<dyn Fn(Option<String>) + Send + Sync>,
    worker: Mutex<Option<(Arc<Signal>, JoinHandle<()>)>>,
}

struct Run {
    config: Config,
    store: Arc<AccountStore>,
    owners: Arc<Owners>,
    headless: Arc<HeadlessManager>,
    note: Arc<dyn Fn(Option<String>) + Send + Sync>,
    signal: Arc<Signal>,
}

/// A window and what it was like before.
struct Seen {
    pid: u32,
    window: Handle,
    visible: bool,
    hidden: bool,
    placement: Option<WindowPlacement>,
}

impl AntiAfk {
    pub fn new(
        store: Arc<AccountStore>,
        owners: Arc<Owners>,
        headless: Arc<HeadlessManager>,
        note: impl Fn(Option<String>) + Send + Sync + 'static,
    ) -> Self {
        Self { store, owners, headless, note: Arc::new(note), worker: Mutex::default() }
    }

    /// Starts to wait for the next time, also when it is already running.
    pub fn start(&self, config: Config) {
        self.stop();
        let signal = Arc::new(Signal::default());
        let (store, owners, headless) = (self.store.clone(), self.owners.clone(), self.headless.clone());
        let run = Run { config, store, owners, headless, note: self.note.clone(), signal: signal.clone() };
        match thread::Builder::new().name("anti-afk".into()).spawn(move || run.work()) {
            Ok(thread) => {
                *lock(&self.worker) = Some((signal, thread));
                say!("[Anti-AFK] Started");
            }
            Err(error) => say!("[Anti-AFK] Error: {error}"),
        }
    }

    pub fn stop(&self) {
        // The thread ends on its own, it only has to put the windows back.
        if let Some((signal, _)) = lock(&self.worker).take() {
            signal.set(|wanted| wanted.stop = true);
            say!("[Anti-AFK] Stopped");
        }
    }

    /// Like [`Self::stop`], but waits until the windows are back in place.
    pub fn finish(&self) {
        let thread = lock(&self.worker).take();
        if let Some((signal, thread)) = thread {
            signal.set(|wanted| wanted.stop = true);
            let _ = thread.join();
        }
    }

    /// Does not wait for the next time.
    pub fn trigger(&self) {
        if let Some((signal, _)) = lock(&self.worker).as_ref() {
            signal.set(|wanted| wanted.now = true);
            say!("[Anti-AFK] Manual maintenance requested");
        }
    }
}

impl Run {
    /// The clients that get the key.
    fn clients(&self) -> Vec<u32> {
        let running = clients::running();
        if !self.config.only_chosen {
            return running.iter().map(|client| client.identity.pid).collect();
        }
        let accounts = self.config.accounts.iter().filter_map(|name| self.store.get(name));
        let wanted: HashSet<String> = accounts.map(|account| account.user_id).filter(|id| !id.is_empty()).collect();
        let owners = self.owners.known(&running);
        // The client the user plays in must not get a key because of a guess.
        let is_wanted = |client: &Identity| {
            owners.get(client).is_some_and(|owner| wanted.contains(&owner.user_id) && owner.is_sure(*client))
        };
        running.iter().map(|client| client.identity).filter(is_wanted).map(|client| client.pid).collect()
    }

    fn work(&self) {
        let pause = (self.config.minutes * 60).max(60);
        let (mut next, mut failed, mut tries) = (pause, Vec::new(), 0);
        loop {
            let ready = self.wait(next);
            if self.config.countdown {
                (self.note)(None);
            }
            match ready {
                Err(Stopped) => return,
                Ok(Woken::Now) => (failed, tries) = (Vec::new(), 0),
                Ok(_) => {}
            }
            failed = self.press_in_clients(&failed);
            tries += 1;
            if failed.is_empty() || tries > RETRIES {
                (next, failed, tries) = (pause, Vec::new(), 0);
            } else {
                next = RETRY;
            }
        }
    }

    /// Waits for the next time, the end of it with a countdown.
    fn wait(&self, seconds: u64) -> Result<Woken, Stopped> {
        let countdown = seconds.min(COUNTDOWN);
        if seconds > countdown {
            match self.signal.wait(Duration::from_secs(seconds - countdown)) {
                Woken::Stopped => return Err(Stopped),
                Woken::Now => return Ok(Woken::Now),
                Woken::Time => {}
            }
        }
        // Nobody has to be warned when no window will come to the front.
        let is_shown = self.config.countdown && !self.clients().is_empty();
        for left in (1..=countdown).rev() {
            if is_shown {
                (self.note)(Some(format!("Anti-AFK Maintenance in {left}s")));
            }
            match self.signal.wait(Duration::from_secs(1)) {
                Woken::Stopped => return Err(Stopped),
                Woken::Now => return Ok(Woken::Now),
                Woken::Time => {}
            }
        }
        Ok(Woken::Time)
    }

    /// Presses the key in the clients of `only`, or in all of them without a list.
    /// Returns the ones where it did not work.
    fn press_in_clients(&self, only: &[u32]) -> Vec<u32> {
        let mut pids = self.clients();
        pids.retain(|pid| only.is_empty() || only.contains(pid));
        if pids.is_empty() {
            say!("[Anti-AFK] No Roblox clients to press a key in");
            return pids;
        }
        let windows = screen::windows_of(&pids);
        let seen: Vec<Seen> = pids
            .iter()
            .filter_map(|&pid| {
                let hidden = self.headless.is_hidden(pid);
                let window = screen::main_window(&windows, pid, hidden)?;
                let placement = screen::placement_of(window.handle);
                Some(Seen { pid, window: window.handle, visible: window.visible, hidden, placement })
            })
            .collect();
        if seen.is_empty() {
            say!("[Anti-AFK] No Roblox windows found");
            return pids;
        }

        let original = screen::foreground_window();
        for window in &seen {
            match self.press_in(window) {
                Ok(true) => pids.retain(|pid| *pid != window.pid),
                Ok(false) => {}
                Err(Stopped) => break,
            }
        }
        for window in &seen {
            self.put_back(window);
        }
        if let Some(original) = original
            && screen::window_exists(original)
        {
            focus(original);
        }
        if !pids.is_empty() && !self.signal.is_stopped() {
            say!("[Anti-AFK] It did not work in {} Roblox windows, trying them again", pids.len());
        }
        pids
    }

    fn press_in(&self, seen: &Seen) -> Result<bool, Stopped> {
        let (window, pid) = (seen.window, seen.pid);
        if seen.hidden {
            self.headless.pause(pid);
        }
        screen::maximize_window(window);
        self.signal.pause(250)?;
        if !focus(window) {
            say!("[Anti-AFK] Could not focus Roblox window {window} for PID {pid}");
            return Ok(false);
        }
        let works = self.press()?;
        if works {
            say!("[Anti-AFK] Action sent to Roblox window {window} for PID {pid}");
        } else {
            say!("[Anti-AFK] Input failed for Roblox window {window} for PID {pid}");
        }
        Ok(works)
    }

    fn press(&self) -> Result<bool, Stopped> {
        let Some(press) = Press::from_name(&self.config.key) else { return Ok(false) };
        // Shorter than this, the game does not notice it.
        let hold = match press {
            Press::Mouse(_) => 150,
            Press::Wheel { .. } => 0,
            Press::Key { .. } | Press::Letter(_) => 200,
        };
        for _ in 0..self.config.press_count {
            // A key that went down always goes up again.
            let down = screen::send_input(press, true);
            thread::sleep(Duration::from_millis(hold));
            let up = screen::send_input(press, false);
            if !down || !up {
                return Ok(false);
            }
            self.signal.pause(100)?;
        }
        Ok(true)
    }

    fn put_back(&self, seen: &Seen) {
        if !screen::window_exists(seen.window) {
            return;
        }
        if let Some(placement) = &seen.placement {
            screen::place_window(seen.window, placement);
        }
        if seen.hidden {
            self.headless.resume(seen.pid);
        } else if !seen.visible {
            screen::conceal_window(seen.window);
        }
    }
}

/// Brings a window to the front. Windows does not always do it at the first try.
fn focus(window: Handle) -> bool {
    for attempt in 0..5 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(100));
        }
        if !screen::window_exists(window) {
            return false;
        }
        if screen::focus_window(window) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::store::testing::store;
    use crate::platform::fake::World;

    fn run(folder: &std::path::Path, key: &str) -> Run {
        let store = store(folder);
        let owners = Arc::new(Owners::new(store.clone()));
        let headless = Arc::new(HeadlessManager::new(store.clone(), owners.clone(), Settings::new(folder), || {}));
        let mut config = Config::load(&Settings::new(folder));
        (config.key, config.press_count) = (key.into(), 2);
        Run { config, store, owners, headless, note: Arc::new(|_| {}), signal: Arc::default() }
    }

    #[test]
    fn keys_are_pressed_in_every_window() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let run = run(folder.path(), "f5");
        assert!(run.press_in_clients(&[]).is_empty(), "nothing runs");
        world.start(1, 1000.0, "");
        world.start(2, 1001.0, "");
        assert_eq!(run.press_in_clients(&[]), [1, 2], "there is no window");
        let (first, second, editor) = (world.window(1, "Roblox"), world.window(2, "Bob"), world.window(9, "Editor"));
        assert!(run.press_in_clients(&[]).is_empty());

        let key = Press::Key { code: 0x74, extended: false };
        let pressed = |window| vec![(Some(window), key, true), (Some(window), key, false)].repeat(2);
        assert_eq!(world.inputs(), [pressed(first), pressed(second)].concat());
        // Everything is like before.
        assert_eq!(screen::foreground_window(), Some(editor));
        assert!(!world.is_maximized(first) && !world.is_maximized(second));

        // A window that does not come to the front is tried again soon, without the others.
        world.shy(first, true);
        assert_eq!(run.press_in_clients(&[]), [1]);
        assert_eq!(world.inputs().len(), 12);
        assert_eq!(run.press_in_clients(&[1]), [1]);
        world.shy(first, false);
        assert!(run.press_in_clients(&[1]).is_empty());
        assert_eq!(world.inputs()[12..], pressed(first));
    }

    #[test]
    fn only_chosen_accounts_get_the_key() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let mut run = run(folder.path(), "space");
        (run.config.only_chosen, run.config.accounts) = (true, vec!["A".into(), "gone".into()]);
        for (pid, user) in [(1, 11), (2, 22), (3, 99)] {
            world.start(pid, 1000.0 * f64::from(pid), "");
            world.log(1000 * i64::from(pid) + 1, &format!("log{pid}"), &format!("userid:{user},"));
        }
        let windows = [1, 2, 3].map(|pid| world.window(pid, "Roblox"));
        // While it is only a guess who plays where, nobody gets the key.
        assert!(run.press_in_clients(&[]).is_empty() && world.inputs().is_empty());
        (1..=3).for_each(|pid| world.keep_open(pid, &format!("log{pid}")));
        assert!(run.press_in_clients(&[]).is_empty());
        assert_eq!(world.inputs().len(), 4);
        assert!(world.inputs().iter().all(|(window, ..)| *window == Some(windows[0])));
        // Nobody is chosen: nothing happens, and nothing is tried again.
        run.config.accounts.clear();
        assert!(run.press_in_clients(&[]).is_empty());
        assert_eq!(world.inputs().len(), 4);

        let settings = Settings::new(folder.path());
        let config = Config { only_chosen: true, accounts: vec!["A".into()], ..Config::load(&settings) };
        config.save(&settings);
        assert_eq!(Config::load(&settings), config);
    }

    #[test]
    fn the_countdown_is_only_shown_when_a_client_runs() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let notes = Arc::new(Mutex::new(Vec::new()));
        let shown = notes.clone();
        let run = Run { note: Arc::new(move |note| lock(&shown).extend(note)), ..run(folder.path(), "w") };
        // The countdown shows its first number and then notices the end.
        run.signal.set(|wanted| wanted.stop = true);
        assert!(run.wait(1).is_err());
        assert!(lock(&notes).is_empty());
        world.start(1, 1000.0, "");
        assert!(run.wait(1).is_err());
        assert_eq!(*lock(&notes), ["Anti-AFK Maintenance in 1s"]);
    }

    #[test]
    fn a_pause_ends_when_the_user_wants() {
        let signal = Arc::new(Signal::default());
        assert_eq!(signal.wait(Duration::from_millis(1)), Woken::Time);
        signal.set(|wanted| wanted.now = true);
        assert!(signal.pause(1).is_ok(), "only the pause between two times ends early");
        assert_eq!(signal.wait(Duration::from_secs(60)), Woken::Now);
        assert_eq!(signal.wait(Duration::from_millis(1)), Woken::Time);
        signal.set(|wanted| (wanted.now, wanted.stop) = (true, true));
        assert_eq!(signal.wait(Duration::from_secs(60)), Woken::Stopped);
        assert!(signal.pause(60_000).is_err());
    }
}
