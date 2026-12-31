//! A preset that a shortcut wants to start. The copy of the program that is open already finds it in the data folder.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::core::atomic;

pub const OPTION: &str = "--preset";
pub const FILE: &str = "start_request.json";
/// An older request was left behind and nobody waits for it any more.
const LONGEST: u64 = 60;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Takes `--preset <name>` out of the arguments.
pub fn take_argument(arguments: &mut Vec<OsString>) -> Option<String> {
    let index = arguments.iter().position(|argument| argument == OPTION)?;
    arguments.remove(index);
    let name = (index < arguments.len()).then(|| arguments.remove(index))?;
    Some(name.to_string_lossy().trim().to_owned()).filter(|name| !name.is_empty())
}

pub fn write(data_dir: &Path, preset: &str) -> io::Result<()> {
    let request = json!({"preset": preset, "time": now()});
    atomic::write_json(&data_dir.join(FILE), &request, ".start_request.", false)
}

/// The preset to start now. It is only returned once.
pub fn take(data_dir: &Path) -> Option<String> {
    let path = data_dir.join(FILE);
    let request: Value = serde_json::from_slice(&fs::read(&path).ok()?).unwrap_or_default();
    // A request that cannot be deleted would start again and again.
    fs::remove_file(&path).ok()?;
    let age = now().abs_diff(request["time"].as_u64()?);
    request["preset"].as_str().filter(|_| age <= LONGEST).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_found_once() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(take(folder.path()), None);
        write(folder.path(), "Pet farm").unwrap();
        assert_eq!(take(folder.path()).as_deref(), Some("Pet farm"));
        assert_eq!(take(folder.path()), None);
        for old in [json!({"preset": "A", "time": now() - 100}), json!({"preset": "A"}), json!(3)] {
            fs::write(folder.path().join(FILE), old.to_string()).unwrap();
            assert_eq!(take(folder.path()), None, "{old}");
            assert!(!folder.path().join(FILE).exists());
        }
    }

    #[test]
    fn the_argument_is_taken_out() {
        let run = |list: &[&str]| {
            let mut arguments: Vec<OsString> = list.iter().map(OsString::from).collect();
            let preset = take_argument(&mut arguments);
            (preset, arguments.len())
        };
        assert_eq!(run(&["a", "--preset", "Pet farm", "b"]), (Some("Pet farm".into()), 2));
        assert_eq!(run(&["--preset"]), (None, 0));
        assert_eq!(run(&["--preset", " "]), (None, 0));
        assert_eq!(run(&["a"]), (None, 1));
    }
}
