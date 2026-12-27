//! Writes that never leave a half-written file behind.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use crate::say;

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
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        fs::create_dir_all(folder)?;
    }
    let temporary = temporary_name(path, prefix);
    let written = (|| {
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(content)?;
        if sync {
            file.sync_all()?;
        }
        drop(file);
        fs::rename(&temporary, path)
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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replaces_the_file_and_leaves_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("deep").join("data.json");
        write_json(&path, &json!({"a": 1}), ".x.", true).unwrap();
        write_json(&path, &json!({"a": [], "b": "é"}), ".x.", false).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\n  \"a\": [],\n  \"b\": \"é\"\n}"
        );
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
    fn quarantine_keeps_the_content() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "{broken").unwrap();
        quarantine(&path);
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(folder.path().join("settings.json.corrupt")).unwrap(),
            "{broken"
        );
    }
}
