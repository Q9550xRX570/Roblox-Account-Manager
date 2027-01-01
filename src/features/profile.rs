//! The folder with everything the program saves.

use std::fs;
use std::io;
use std::path::Path;

use crate::features::diagnostics;

const FILES: [&str; 20] = [
    "saved_accounts.json",
    "saved_accounts.json.bak",
    // Left behind when the computer was turned off while the accounts were saved.
    "saved_accounts.json.tmp",
    "saved_accounts.json.bak.tmp",
    "ui_settings.json",
    "groups.json",
    "favorites.json",
    "recent_games.json",
    "recent_users.json",
    "auto_rejoin.json",
    "presets.json",
    crate::features::auto_backup::FILE,
    "schedule.json",
    crate::features::start_request::FILE,
    "RobloxSettings.json",
    "handle64.exe",
    "handle64.download",
    "icon.ico",
    crate::core::format::FILE,
    // Last, so a wipe that stops halfway still asks for the password.
    "encryption_config.json",
];
const FOLDERS: [&str; 5] = ["logs", "themes", "avatar_cache", "Chromium", "crash_logs"];

fn if_there(result: io::Result<()>) -> io::Result<()> {
    result.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

/// Deletes what the program saved. Other files in the folder stay, it can be any folder.
pub fn wipe(folder: &Path) -> io::Result<()> {
    let log = diagnostics::release_session_log();
    let result = (|| {
        for name in FOLDERS {
            // Links are deleted without what they point to.
            if_there(fs::remove_dir_all(folder.join(name)))?;
        }
        for name in FILES {
            if_there(fs::remove_file(folder.join(name)))?;
            if_there(fs::remove_file(folder.join(format!("{name}.corrupt"))))?;
        }
        Ok(())
    })();
    diagnostics::resume_session_log(log);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_the_program_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        for name in ["saved_accounts.json", "encryption_config.json", "groups.json.corrupt", "holiday.jpg"] {
            fs::write(path(name), "x").unwrap();
        }
        fs::create_dir_all(path("themes/one")).unwrap();
        wipe(folder.path()).unwrap();
        let left: Vec<_> = fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["holiday.jpg"]);
    }
}
