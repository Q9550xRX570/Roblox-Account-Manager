//! Writes that never leave a half-written file behind, and reads that wait for other programs.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::say;

/// Repeats work with a file for a moment while another program, such as a virus scanner, has it open.
fn patiently<T>(work: impl Fn() -> io::Result<T>) -> io::Result<T> {
    // Windows calls this a sharing violation or a lock violation.
    let is_busy = |error: &io::Error| {
        let is_shared = cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33));
        is_shared || error.kind() == io::ErrorKind::PermissionDenied
    };
    for pause in [10, 30, 60] {
        match work() {
            Err(error) if is_busy(&error) => thread::sleep(Duration::from_millis(pause)),
            result => return result,
        }
    }
    work()
}

/// Reads a file. A missing file is nothing, every other problem is an error.
pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    patiently(|| match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    })
}

/// Gives a finished file the name of the one it replaces.
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    testing::count()?;
    patiently(|| fs::rename(from, to))
}

fn temporary_name(target: &Path, prefix: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let name = format!("{prefix}{:x}{time:x}{unique:x}.tmp", std::process::id());
    target.with_file_name(name)
}

/// Replaces `path` with `content` in one step.
pub fn write(path: &Path, content: &[u8], prefix: &str, sync: bool) -> io::Result<()> {
    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder)?;
    }
    let temporary = temporary_name(path, prefix);
    let written = (|| {
        let mut file = File::options().write(true).create_new(true).open(&temporary)?;
        file.write_all(content)?;
        if sync {
            file.sync_all()?;
        }
        drop(file);
        replace(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Replaces `path` with readable JSON in one step.
pub fn write_json(path: &Path, value: &Value, prefix: &str, sync: bool) -> io::Result<()> {
    write(path, super::json::pretty(value).as_bytes(), prefix, sync)
}

/// Moves an unreadable file out of the way, so it is not overwritten.
pub fn quarantine(path: &Path) {
    let mut target = OsString::from(path);
    target.push(".corrupt");
    if fs::rename(path, &target).is_err() {
        return;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    say!("[WARNING] {name} could not be read. It was moved to {name}.corrupt.");
}

#[cfg(test)]
pub mod testing {
    use std::cell::RefCell;
    use std::io;
    use std::ops::Range;

    thread_local!(static FILES: RefCell<(u32, Range<u32>)> = const { RefCell::new((0, 0..0)) });

    /// Counts the files this thread writes from now on. Those with these numbers fail, like with a full disk.
    pub fn refuse(files: Range<u32>) {
        FILES.set((0, files));
    }

    pub(super) fn count() -> io::Result<()> {
        FILES.with_borrow_mut(|(count, refused)| {
            *count += 1;
            if refused.contains(&(*count - 1)) { Err(io::Error::other("refused by the test")) } else { Ok(()) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replaces_the_file_and_leaves_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("deep").join("data.json");
        write_json(&path, &json!({"a": 1}), ".x.", true).unwrap();
        write_json(&path, &json!({"a": [], "b": "é"}), ".x.", false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\n  \"a\": [],\n  \"b\": \"é\"\n}");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn failed_write_keeps_the_old_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("taken");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("inside"), "x").unwrap();
        assert!(write(&path, b"new", ".x.", false).is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_missing_file_is_not_a_problem() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data.json");
        assert_eq!(read(&path).unwrap(), None);
        fs::write(&path, "x").unwrap();
        assert_eq!(read(&path).unwrap().as_deref(), Some(&b"x"[..]));
        assert!(read(folder.path()).is_err());
    }

    #[test]
    fn short_locks_are_waited_for() {
        let tries = std::cell::Cell::new(0);
        let busy_until = |last: u32| {
            tries.set(0);
            patiently(|| {
                tries.set(tries.get() + 1);
                if tries.get() < last { Err(io::Error::from(io::ErrorKind::PermissionDenied)) } else { Ok(()) }
            })
        };
        assert!(busy_until(3).is_ok());
        assert_eq!(tries.get(), 3);
        assert!(busy_until(9).is_err());
        assert_eq!(tries.get(), 4);
    }

    #[test]
    fn quarantine_keeps_the_content() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "{broken").unwrap();
        quarantine(&path);
        assert!(!path.exists());
        assert_eq!(fs::read_to_string(folder.path().join("settings.json.corrupt")).unwrap(), "{broken");
    }
}
