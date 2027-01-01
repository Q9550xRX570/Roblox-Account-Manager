//! `ui_settings.json`, cached and safe to use from every thread.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};

use super::{atomic, json};
use crate::say;

const FILE: &str = "ui_settings.json";
/// How often to look whether the file was changed by another program.
const CHECK_EVERY: Duration = Duration::from_millis(500);

struct Cache {
    values: Map<String, Value>,
    loaded: bool,
    /// The file is there but could not be read, so it must not be overwritten.
    unreadable: bool,
    modified: Option<SystemTime>,
    checked: Option<Instant>,
}

/// Cheap to clone, all clones share the same file.
#[derive(Clone)]
pub struct Settings {
    path: Arc<PathBuf>,
    cache: Arc<Mutex<Cache>>,
}

impl Settings {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: Arc::new(data_dir.join(FILE)),
            cache: Arc::new(Mutex::new(Cache {
                values: Map::new(),
                loaded: false,
                unreadable: false,
                modified: None,
                checked: None,
            })),
        }
    }

    fn modified(&self) -> Option<SystemTime> {
        fs::metadata(&*self.path).and_then(|data| data.modified()).ok()
    }

    fn fresh(&self) -> MutexGuard<'_, Cache> {
        let mut cache = self.cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if (cache.loaded || cache.unreadable) && cache.checked.is_some_and(|at| at.elapsed() < CHECK_EVERY) {
            return cache;
        }
        let modified = self.modified();
        if cache.loaded && !cache.unreadable && cache.modified == modified {
            cache.checked = Some(Instant::now());
            return cache;
        }
        let bytes = atomic::read(&self.path);
        cache.checked = Some(Instant::now());
        cache.unreadable = bytes.is_err();
        cache.values = match bytes {
            Ok(Some(bytes)) => match serde_json::from_slice(&bytes) {
                Ok(Value::Object(values)) => values,
                _ => {
                    // Keep the bad file, the next save must not overwrite it.
                    atomic::quarantine(&self.path);
                    Map::new()
                }
            },
            Ok(None) => Map::new(),
            Err(error) => {
                // The last values are used until it works again.
                say!("[WARNING] The settings could not be read: {error}");
                return cache;
            }
        };
        cache.modified = self.modified();
        cache.loaded = true;
        cache
    }

    fn store(&self, cache: &mut Cache, values: Map<String, Value>) -> io::Result<()> {
        if cache.unreadable {
            return Err(io::Error::other("the file with the other settings cannot be read right now"));
        }
        atomic::write_json(&self.path, &Value::Object(values.clone()), ".ui_settings.", true)?;
        cache.values = values;
        cache.modified = self.modified();
        cache.checked = Some(Instant::now());
        cache.loaded = true;
        Ok(())
    }

    /// Whether the saved values are known. Not when the file is there but cannot be read right now.
    pub fn is_readable(&self) -> bool {
        !self.fresh().unreadable
    }

    pub fn load(&self) -> Map<String, Value> {
        self.fresh().values.clone()
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.fresh().values.get(key).cloned()
    }

    /// Returns whether the file changed.
    pub fn save(&self, key: &str, value: impl Into<Value>) -> io::Result<bool> {
        let value = value.into();
        let mut cache = self.fresh();
        if cache.values.get(key) == Some(&value) {
            return Ok(false);
        }
        let mut values = cache.values.clone();
        values.insert(key.to_owned(), value);
        self.store(&mut cache, values)?;
        Ok(true)
    }

    pub fn remove(&self, key: &str) -> io::Result<bool> {
        let mut cache = self.fresh();
        if !cache.values.contains_key(key) {
            return Ok(false);
        }
        let mut values = cache.values.clone();
        values.shift_remove(key);
        self.store(&mut cache, values)?;
        Ok(true)
    }

    pub fn replace(&self, values: Map<String, Value>) -> io::Result<bool> {
        let mut cache = self.fresh();
        if cache.values == values {
            return Ok(false);
        }
        self.store(&mut cache, values)?;
        Ok(true)
    }

    /// Reads the file again on the next use.
    pub fn invalidate(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.loaded = false;
        cache.checked = None;
    }

    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.get(key).map_or(default, |value| json::truthy(&value))
    }

    pub fn text(&self, key: &str) -> String {
        self.get(key).and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default()
    }

    /// A whole number inside `range`, otherwise `default`.
    pub fn integer(&self, key: &str, default: i64, range: std::ops::RangeInclusive<i64>) -> i64 {
        match self.get(key) {
            Some(Value::Bool(_)) | None => default,
            Some(value) => json::integer(&value)
                .map_or(default, |number| number.clamp(*range.start(), *range.end())),
        }
    }

    /// A number inside `range`, otherwise `default`.
    pub fn number(&self, key: &str, default: f64, range: std::ops::RangeInclusive<f64>) -> f64 {
        match self.get(key) {
            Some(Value::Bool(_)) | None => default,
            Some(value) => json::number(&value)
                .map_or(default, |number| number.clamp(*range.start(), *range.end())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_survive_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        assert!(settings.save("launch_delay_seconds", 1.5).unwrap());
        assert!(!settings.save("launch_delay_seconds", 1.5).unwrap());
        assert!(settings.save("enable_topmost", true).unwrap());
        assert!(settings.remove("enable_topmost").unwrap());
        assert!(!settings.remove("enable_topmost").unwrap());

        let again = Settings::new(folder.path());
        assert_eq!(again.load(), json!({"launch_delay_seconds": 1.5}).as_object().unwrap().clone());
    }

    #[test]
    fn broken_file_is_kept_aside() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(FILE), "[1, 2]").unwrap();
        let settings = Settings::new(folder.path());
        assert!(settings.load().is_empty());
        assert!(folder.path().join("ui_settings.json.corrupt").exists());
        settings.save("a", 1).unwrap();
        assert_eq!(settings.integer("a", 0, 0..=9), 1);
    }

    #[test]
    fn a_file_that_comes_back_unchanged_can_be_saved_again() {
        let folder = tempfile::tempdir().unwrap();
        let (path, away) = (folder.path().join(FILE), folder.path().join("away"));
        let settings = Settings::new(folder.path());
        settings.save("a", 1).unwrap();
        fs::rename(&path, &away).unwrap();
        fs::create_dir(&path).unwrap();
        settings.invalidate();
        assert!(settings.save("a", 2).is_err());
        fs::remove_dir(&path).unwrap();
        // With the same time as before.
        fs::rename(&away, &path).unwrap();
        settings.invalidate();
        settings.save("a", 2).unwrap();
        assert!(settings.is_readable());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_overwritten() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(FILE);
        // Reading a folder fails like reading a file that another program has open.
        fs::create_dir(&path).unwrap();
        let settings = Settings::new(folder.path());
        assert_eq!(settings.get("a"), None);
        assert!(!settings.is_readable());
        assert!(settings.save("a", 1).is_err());
        fs::remove_dir(&path).unwrap();
        fs::write(&path, r#"{"a": 2, "b": 3}"#).unwrap();
        settings.invalidate();
        settings.save("a", 4).unwrap();
        assert_eq!(settings.integer("b", 0, 0..=9), 3);
    }

    #[test]
    fn numbers_are_kept_in_range() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        settings.save("n", 900).unwrap();
        assert_eq!(settings.integer("n", 20, 0..=100), 100);
        settings.save("n", "abc").unwrap();
        assert_eq!(settings.integer("n", 20, 0..=100), 20);
        settings.save("n", "2.5").unwrap();
        assert_eq!(settings.number("n", 1.0, 0.0..=10.0), 2.5);
        settings.save("n", true).unwrap();
        assert_eq!(settings.integer("n", 20, 0..=100), 20);
    }

    #[test]
    fn changes_from_outside_are_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        settings.save("a", 1).unwrap();
        fs::write(folder.path().join(FILE), r#"{"a": 2}"#).unwrap();
        settings.invalidate();
        assert_eq!(settings.get("a"), Some(json!(2)));
    }
}
