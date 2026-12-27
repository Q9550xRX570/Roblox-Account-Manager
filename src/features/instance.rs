//! Only one copy of the program works with a data folder at a time. Two of them would
//! overwrite each other's accounts and settings.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::platform::Instance;
use crate::say;

/// Tells a new copy that the one before is still busy ending.
pub const RESTARTED: &str = "--restarted";
/// How long the end of a program can take, with open browsers for example.
const LONGEST_END: Duration = Duration::from_secs(20);

pub enum Claim {
    /// The folder is free. Nothing when Windows could not tell.
    Free(Option<Instance>),
    /// Another copy uses the folder. It was asked to show itself.
    Taken,
}

/// The same for every way to write the path of a folder.
fn name_of(data_dir: &Path) -> String {
    let path = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned());
    let hash = Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes());
    let hash: String = hash.iter().take(16).map(|byte| format!("{byte:02x}")).collect();
    format!("RobloxAccountManager-{hash}")
}

/// Takes a data folder for this copy. `waits` gives the copy before some time to end.
pub fn claim(data_dir: &Path, waits: bool) -> Claim {
    let name = name_of(data_dir);
    let start = Instant::now();
    loop {
        match Instance::claim(&name) {
            Ok(instance) if instance.is_first => return Claim::Free(Some(instance)),
            Ok(_) if waits && start.elapsed() < LONGEST_END => {}
            Ok(other) => {
                if let Err(error) = other.call() {
                    say!("[WARNING] The program that is open could not be reached: {error}");
                }
                return Claim::Taken;
            }
            Err(error) => {
                say!("[WARNING] Could not look for another copy of the program: {error}");
                return Claim::Free(None);
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_one_name() {
        let folder = tempfile::tempdir().unwrap();
        let (one, two) = (folder.path().join("one"), folder.path().join("two"));
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        assert_eq!(name_of(&one), name_of(&two.join("..").join("one")));
        assert_ne!(name_of(&one), name_of(&two));
        assert!(!name_of(&one).contains('\\'));
    }
}
