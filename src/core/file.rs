//! A JSON file that is kept in memory.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;

use super::atomic;
use crate::say;

/// Lists such as groups or favorites. `T` checks and converts what the file contains.
pub struct Stored<T> {
    path: PathBuf,
    prefix: &'static str,
    value: Mutex<T>,
    write: fn(&T) -> Value,
    version: AtomicU64,
    /// The file is there but could not be read, so it must not be overwritten.
    unreadable: bool,
}

impl<T: Clone + PartialEq + Default> Stored<T> {
    /// `read` returns `None` for something that cannot be this file. Such a file is moved
    /// aside instead of being overwritten.
    pub fn open(
        path: PathBuf,
        prefix: &'static str,
        read: fn(Value) -> Option<T>,
        write: fn(&T) -> Value,
    ) -> Self {
        let bytes = atomic::read(&path);
        let unreadable = bytes.is_err();
        let value = match bytes {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes).ok().and_then(read).unwrap_or_else(|| {
                atomic::quarantine(&path);
                T::default()
            }),
            Ok(None) => T::default(),
            Err(error) => {
                say!("[ERROR] {} could not be read: {error}", path.display());
                T::default()
            }
        };
        Self { path, prefix, value: Mutex::new(value), write, version: AtomicU64::new(0), unreadable }
    }

    fn lock(&self) -> MutexGuard<'_, T> {
        self.value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get(&self) -> T {
        self.lock().clone()
    }

    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.lock())
    }

    /// Grows with every change, so views know when to update.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Changes the value and saves it. When it cannot be saved, nothing changes.
    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> io::Result<R> {
        let mut value = self.lock();
        let mut next = value.clone();
        let result = change(&mut next);
        if next != *value {
            if self.unreadable {
                let text = "the file could not be read when the program started, start the program again";
                return Err(io::Error::other(text));
            }
            atomic::write_json(&self.path, &(self.write)(&next), self.prefix, true)?;
            *value = next;
            self.version.fetch_add(1, Ordering::AcqRel);
        }
        Ok(result)
    }
}
