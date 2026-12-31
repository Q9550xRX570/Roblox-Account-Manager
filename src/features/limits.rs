//! Frames per second and graphics of Roblox, lower for accounts that only wait.
//!
//! All clients share one file with settings and read it when they start, so it is written before every launch.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::roblox_settings::RobloxSettings;
use crate::core::Settings;
use crate::say;

pub const ENABLED: &str = "roblox_limits";
pub const FPS: &str = "roblox_fps";
pub const GRAPHICS: &str = "roblox_graphics";
pub const LOW_FPS: &str = "roblox_low_fps";
pub const LOW_GRAPHICS: &str = "roblox_low_graphics";
const LOW: &str = "low_performance_accounts";

/// How long a client that was started before may need until it has read the file.
const READ_TIME: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });

/// What the settings have at first, and what they can have.
pub const NORMAL: (i64, i64) = (60, 0);
pub const LOWER: (i64, i64) = (30, 1);
pub const FPS_RANGE: std::ops::RangeInclusive<i64> = 10..=240;
pub const GRAPHICS_RANGE: std::ops::RangeInclusive<i64> = 0..=10;

/// The accounts that get the lower values.
pub fn low_accounts(settings: &Settings) -> Vec<String> {
    let names = settings.get(LOW);
    let names = names.as_ref().and_then(Value::as_array).into_iter().flatten();
    names.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The setting after some accounts were added or removed.
pub fn change_low(settings: &Settings, names: &[String], low: bool) -> (&'static str, Value) {
    let mut accounts = low_accounts(settings);
    accounts.retain(|account| !names.contains(account));
    if low {
        accounts.extend(names.iter().cloned());
    }
    (LOW, json!(accounts))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Values {
    fps: i64,
    graphics: i64,
}

pub struct Limits {
    settings: Settings,
    roblox: Arc<RobloxSettings>,
    /// The last launch and its values.
    last: Mutex<Option<(Instant, Values)>>,
}

impl Limits {
    pub fn new(settings: Settings, roblox: Arc<RobloxSettings>) -> Self {
        Self { settings, roblox, last: Mutex::default() }
    }

    fn values(&self, account: &str) -> Option<Values> {
        if !self.settings.flag(ENABLED, false) {
            return None;
        }
        let is_low = low_accounts(&self.settings).iter().any(|name| name == account);
        let (fps, graphics, default) = if is_low { (LOW_FPS, LOW_GRAPHICS, LOWER) } else { (FPS, GRAPHICS, NORMAL) };
        Some(Values {
            fps: self.settings.integer(fps, default.0, FPS_RANGE),
            graphics: self.settings.integer(graphics, default.1, GRAPHICS_RANGE),
        })
    }

    /// Accounts with the same values behind each other, so the file changes only once. The normal ones are first.
    pub fn sorted(&self, accounts: &[String]) -> Vec<String> {
        let mut sorted = accounts.to_vec();
        if self.settings.flag(ENABLED, false) {
            let low = low_accounts(&self.settings);
            sorted.sort_by_key(|account| low.contains(account));
        }
        sorted
    }

    /// Writes the values for an account that is launched now. A problem does not keep it from playing.
    pub fn apply(&self, account: &str) {
        let Some(values) = self.values(account) else { return };
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((time, before)) = *last
            && before != values
        {
            thread::sleep(READ_TIME.saturating_sub(time.elapsed()));
        }
        let changes = [("FramerateCap", values.fps.to_string()), ("SavedQualityLevel", values.graphics.to_string())];
        match self.roblox.set_now(&changes) {
            Ok(()) => say!("[INFO] {account}: {} FPS, graphics {}", values.fps, values.graphics),
            Err(failure) => {
                say!("[WARNING] The FPS and graphics of {account} could not be set: {}", failure.message);
            }
        }
        *last = Some((Instant::now(), values));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn low_accounts_get_their_own_values() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("roblox.xml");
        let text = |fps: i64, graphics: i64| {
            format!(
                "<roblox><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">{fps}</int>\
                 <token name=\"SavedQualityLevel\">{graphics}</token></Properties></Item></roblox>"
            )
        };
        fs::write(&file, text(144, 7)).unwrap();
        let settings = Settings::new(folder.path());
        let roblox = Arc::new(RobloxSettings::new(folder.path(), settings.clone()));
        roblox.set_path(&file).unwrap();
        let limits = Limits::new(settings.clone(), roblox);
        let read = || fs::read_to_string(&file).unwrap();
        let (main, other) = ("Main".to_owned(), "Other".to_owned());

        let (key, value) = change_low(&settings, &[other.clone()], true);
        settings.save(key, value).unwrap();
        limits.apply(&other);
        assert_eq!(read(), text(144, 7), "off at first");
        assert_eq!(limits.sorted(&[other.clone(), main.clone()]), [other.clone(), main.clone()]);

        settings.save(ENABLED, true).unwrap();
        settings.save(FPS, 120).unwrap();
        settings.save(GRAPHICS, 8).unwrap();
        limits.apply(&other);
        assert_eq!(read(), text(30, 1));
        limits.apply(&main);
        assert_eq!(read(), text(120, 8));
        assert_eq!(limits.sorted(&[other.clone(), main.clone()]), [main.clone(), other.clone()]);

        let (key, value) = change_low(&settings, &[other.clone()], false);
        settings.save(key, value).unwrap();
        limits.apply(&other);
        assert_eq!(read(), text(120, 8));
        fs::remove_file(&file).unwrap();
        limits.apply(&main);
        assert!(!file.exists(), "nothing is invented");
    }
}
