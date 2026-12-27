//! Presses a key in every Roblox window from time to time, so nobody is kicked for idling.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::clients;
use super::headless::HeadlessManager;
use crate::core::Settings;
use crate::platform::keys::Press;
use crate::platform::screen::{self, Handle, WindowPlacement};
use crate::say;

/// The last seconds before the keys are pressed are counted down.
const COUNTDOWN: u64 = 30;
/// Pause until the next try when something did not work.
const RETRY: u64 = 15;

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
        }
    }

    pub fn save(&self, settings: &Settings) {
        let values = [
            ("anti_afk_key", self.key.clone().into()),
            ("anti_afk_press_count", self.press_count.into()),
            ("anti_afk_interval", self.minutes.into()),
            ("anti_afk_tooltip_enabled", self.countdown.into()),
            ("anti_afk_tooltip_size", self.note_size.into()),
            ("anti_afk_enabled", serde_json::Value::from(self.enabled)),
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
        let state = self
            .changed
            .wait_timeout_while(lock(&self.state), time, |state| !state.stop && !state.now);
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
        let state = self
            .changed
            .wait_timeout_while(lock(&self.state), time, |state| !state.stop);
        if state
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0
            .stop
        {
            Err(Stopped)
        } else {
            Ok(())
        }
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct AntiAfk {
    headless: Arc<HeadlessManager>,
    /// Shows the countdown.
    note: Arc<dyn Fn(Option<String>) + Send + Sync>,
    worker: Mutex<Option<(Arc<Signal>, JoinHandle<()>)>>,
}

struct Run {
    config: Config,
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
        headless: Arc<HeadlessManager>,
        note: impl Fn(Option<String>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            headless,
            note: Arc::new(note),
            worker: Mutex::default(),
        }
    }

    /// Starts to wait for the next time, also when it is already running.
    pub fn start(&self, config: Config) {
        self.stop();
        let signal = Arc::new(Signal::default());
        let run = Run {
            config,
            headless: self.headless.clone(),
            note: self.note.clone(),
            signal: signal.clone(),
        };
        match thread::Builder::new()
            .name("anti-afk".into())
            .spawn(move || run.work())
        {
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
    fn work(&self) {
        let pause = (self.config.minutes * 60).max(60);
        let mut next = pause;
        loop {
            let ready = self.wait(next);
            if self.config.countdown {
                (self.note)(None);
            }
            if ready.is_err() {
                return;
            }
            next = if self.press_everywhere() {
                pause
            } else {
                RETRY
            };
        }
    }

    /// Waits for the next time, the end of it with a countdown.
    fn wait(&self, seconds: u64) -> Result<(), Stopped> {
        let countdown = seconds.min(COUNTDOWN);
        if seconds > countdown {
            match self.signal.wait(Duration::from_secs(seconds - countdown)) {
                Woken::Stopped => return Err(Stopped),
                Woken::Now => return Ok(()),
                Woken::Time => {}
            }
        }
        for left in (1..=countdown).rev() {
            if self.config.countdown {
                (self.note)(Some(format!("Anti-AFK Maintenance in {left}s")));
            }
            match self.signal.wait(Duration::from_secs(1)) {
                Woken::Stopped => return Err(Stopped),
                Woken::Now => return Ok(()),
                Woken::Time => {}
            }
        }
        Ok(())
    }

    /// Returns whether it worked for every client.
    fn press_everywhere(&self) -> bool {
        let pids: Vec<u32> = clients::running()
            .iter()
            .map(|client| client.identity.pid)
            .collect();
        if pids.is_empty() {
            say!("[Anti-AFK] No Roblox processes found");
            return false;
        }
        let windows = screen::windows_of(&pids);
        let seen: Vec<Seen> = pids
            .iter()
            .filter_map(|&pid| {
                let hidden = self.headless.is_hidden(pid);
                let window = screen::main_window(&windows, pid, hidden)?;
                let placement = screen::placement_of(window.handle);
                Some(Seen {
                    pid,
                    window: window.handle,
                    visible: window.visible,
                    hidden,
                    placement,
                })
            })
            .collect();
        if seen.is_empty() {
            say!("[Anti-AFK] No Roblox windows found");
            return false;
        }

        let original = screen::foreground_window();
        let mut done = 0;
        for window in &seen {
            match self.press_in(window) {
                Ok(true) => done += 1,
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
        if done < seen.len() && !self.signal.is_stopped() {
            say!(
                "[Anti-AFK] Completed {done}/{} Roblox windows, retrying failed windows",
                seen.len()
            );
        }
        done == seen.len()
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
        let Some(press) = Press::from_name(&self.config.key) else {
            return Ok(false);
        };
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
    use crate::features::clients::Owners;
    use crate::platform::fake::World;

    fn run(folder: &std::path::Path, key: &str) -> Run {
        let store = store(folder);
        let owners = Arc::new(Owners::new(store.clone()));
        let headless = Arc::new(HeadlessManager::new(
            store,
            owners,
            Settings::new(folder),
            || {},
        ));
        let mut config = Config::load(&Settings::new(folder));
        (config.key, config.press_count) = (key.into(), 2);
        Run {
            config,
            headless,
            note: Arc::new(|_| {}),
            signal: Arc::default(),
        }
    }

    #[test]
    fn keys_are_pressed_in_every_window() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let run = run(folder.path(), "f5");
        assert!(!run.press_everywhere(), "nothing runs");
        world.start(1, 1000.0, "");
        world.start(2, 1001.0, "");
        assert!(!run.press_everywhere(), "there is no window");
        let (first, second, editor) = (
            world.window(1, "Roblox"),
            world.window(2, "Bob"),
            world.window(9, "Editor"),
        );
        assert!(run.press_everywhere());

        let key = Press::Key {
            code: 0x74,
            extended: false,
        };
        let pressed =
            |window| vec![(Some(window), key, true), (Some(window), key, false)].repeat(2);
        assert_eq!(world.inputs(), [pressed(first), pressed(second)].concat());
        // Everything is like before.
        assert_eq!(screen::foreground_window(), Some(editor));
        assert!(!world.is_maximized(first) && !world.is_maximized(second));

        // A window that does not come to the front is tried again soon.
        world.shy(first, true);
        assert!(!run.press_everywhere());
        assert_eq!(world.inputs().len(), 12);
    }

    #[test]
    fn a_pause_ends_when_the_user_wants() {
        let signal = Arc::new(Signal::default());
        assert_eq!(signal.wait(Duration::from_millis(1)), Woken::Time);
        signal.set(|wanted| wanted.now = true);
        assert!(
            signal.pause(1).is_ok(),
            "only the pause between two times ends early"
        );
        assert_eq!(signal.wait(Duration::from_secs(60)), Woken::Now);
        assert_eq!(signal.wait(Duration::from_millis(1)), Woken::Time);
        signal.set(|wanted| (wanted.now, wanted.stop) = (true, true));
        assert_eq!(signal.wait(Duration::from_secs(60)), Woken::Stopped);
        assert!(signal.pause(60_000).is_err());
    }
}
