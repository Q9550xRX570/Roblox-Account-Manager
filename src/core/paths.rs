//! Where the program keeps its files.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::RwLock;

use serde_json::{Value, json};

use super::atomic;

pub const DATA_DIR_ENV: &str = "RAM_DATA_DIR";
const DATA_DIR_OPTION: &str = "--data-dir";
const FOLDER: &str = "AccountManagerData";

static ACTIVE: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Folder of the executable.
pub fn app_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn home_dir() -> PathBuf {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(name).filter(|value| !value.is_empty()).map_or_else(|| PathBuf::from("."), PathBuf::from)
}

pub fn local_app_data() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map_or_else(|| home_dir().join("AppData").join("Local"), PathBuf::from)
}

/// Finds the data folder from the environment. A separate type, so tests do not
/// depend on the machine they run on.
#[derive(Clone, Debug)]
pub struct Locations {
    pub local_app_data: PathBuf,
    pub app_dir: PathBuf,
    pub override_dir: Option<PathBuf>,
}

impl Locations {
    pub fn from_system() -> Self {
        Self {
            local_app_data: local_app_data(),
            app_dir: app_dir(),
            override_dir: env::var(DATA_DIR_ENV)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .map(|value| absolute(&expand(&value))),
        }
    }

    fn config_dir(&self) -> PathBuf {
        self.local_app_data.join("RobloxAccountManager")
    }

    pub fn default_data_dir(&self) -> PathBuf {
        self.config_dir().join(FOLDER)
    }

    fn profile(&self) -> PathBuf {
        self.config_dir().join("profile.json")
    }

    /// Looks at the saved choice before anything is opened. Fails when it is there but cannot be read, the default folder
    /// has other accounts. A damaged one is moved aside and explained once.
    pub fn check_choice(&self) -> Result<Option<String>, String> {
        if self.override_dir.is_some() {
            return Ok(None);
        }
        let path = self.profile();
        let bytes = atomic::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if bytes.is_none_or(|bytes| serde_json::from_slice::<Value>(&bytes).is_ok_and(|value| value.is_object())) {
            return Ok(None);
        }
        atomic::quarantine(&path);
        Ok(Some(format!("The normal folder is used: {}", self.default_data_dir().display())))
    }

    /// The folder chosen in the settings, or the default one.
    pub fn preferred_data_dir(&self) -> PathBuf {
        atomic::read(&self.profile())
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|config| config.get("data_dir")?.as_str().map(PathBuf::from))
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| self.default_data_dir())
    }

    /// Uses another folder from the next start on. `None` goes back to the default.
    pub fn set_preferred_data_dir(&self, path: Option<&Path>) -> Result<(), String> {
        let path = path.map(absolute);
        if let Some(path) = &path {
            let resolve = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if resolve(&self.config_dir()).starts_with(resolve(path)) {
                return Err("Choose a dedicated profile folder.".into());
            }
            let probe = path.join(format!(".write-test-{}", std::process::id()));
            fs::write(&probe, b"").map_err(|error| error.to_string())?;
            let _ = fs::remove_file(probe);
        }
        let value = json!({"data_dir": path.map(|path| path.to_string_lossy().into_owned())});
        atomic::write_json(&self.profile(), &value, ".atomic.", true).map_err(|error| error.to_string())
    }

    pub fn resolve(&self) -> PathBuf {
        self.override_dir.clone().unwrap_or_else(|| self.preferred_data_dir())
    }

    /// Finds the data folder. Data next to the executable, as older versions kept it,
    /// is copied to the default folder once. Also returns a warning for the log.
    pub fn initialize(&self) -> (PathBuf, Option<String>) {
        let active = self.resolve();
        let default = self.default_data_dir();
        if self.override_dir.is_some() || active != default {
            return (active, None);
        }
        let legacy = self.app_dir.join(FOLDER);
        let marker = self.config_dir().join("default-profile-initialized");
        if marker.exists() {
            return (active, None);
        }
        let imported = (|| -> io::Result<()> {
            fs::create_dir_all(self.config_dir())?;
            if !default.exists() && legacy.is_dir() {
                let stage = self.config_dir().join(format!(".profile-import-{}", std::process::id()));
                let copied = copy_folder(&legacy, &stage).and_then(|()| fs::rename(&stage, &default));
                if copied.is_err() {
                    let _ = fs::remove_dir_all(&stage);
                }
                if !default.is_dir() {
                    copied?;
                }
            }
            fs::OpenOptions::new().append(true).create(true).open(&marker).map(drop)
        })();
        match imported {
            Ok(()) => (active, None),
            Err(error) => {
                let active = if !default.is_dir() && legacy.is_dir() { legacy } else { active };
                let warning = format!(
                    "Could not initialize the default data folder: {error}. Active folder: {}",
                    active.display()
                );
                (active, Some(warning))
            }
        }
    }
}

/// Remembers the data folder for the rest of the run.
pub fn set_active(path: PathBuf) {
    *ACTIVE.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(path);
}

pub fn data_dir() -> PathBuf {
    let active = ACTIVE.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    active.unwrap_or_else(|| Locations::from_system().resolve())
}

/// Takes `--data-dir <path>` out of the arguments. Returns the rest and the folder.
pub fn take_data_dir_argument(
    arguments: impl IntoIterator<Item = OsString>,
) -> (Vec<OsString>, Option<OsString>) {
    let mut rest = Vec::new();
    let mut found = None;
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let text = argument.to_string_lossy();
        let value = if text == DATA_DIR_OPTION {
            arguments.next().unwrap_or_default()
        } else if let Some(value) = text.strip_prefix(&format!("{DATA_DIR_OPTION}=")) {
            OsString::from(value)
        } else {
            rest.push(argument);
            continue;
        };
        if value.to_string_lossy().trim().is_empty() {
            eprintln!("[WARNING] {DATA_DIR_OPTION} needs a folder path and was ignored.");
        } else {
            found = Some(value);
        }
    }
    (rest, found)
}

/// Makes a path absolute and removes `.` and `..` without touching the disk.
pub fn absolute(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir().unwrap_or_default().join(path)
    };
    let mut clean = PathBuf::new();
    for part in full.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    clean
}

/// Replaces `~` and environment variables (`%NAME%`, `$NAME`).
pub fn expand(text: &str) -> PathBuf {
    let mut out = String::new();
    let mut rest = text;
    if let Some(after) = rest.strip_prefix('~')
        && (after.is_empty() || after.starts_with(['/', '\\']))
    {
        out.push_str(&home_dir().to_string_lossy());
        rest = after;
    }
    while let Some(at) = rest.find(['%', '$']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let (name, length) = if rest.as_bytes()[at] == b'%' {
            tail.find('%').map_or(("", 0), |end| (&tail[..end], end + 1))
        } else {
            let end = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(tail.len());
            (&tail[..end], end)
        };
        match env::var(name) {
            Ok(value) if !name.is_empty() => {
                out.push_str(&value);
                rest = &tail[length..];
            }
            _ => {
                out.push_str(&rest[at..=at]);
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    PathBuf::from(out)
}

pub fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locations(root: &Path) -> Locations {
        Locations {
            local_app_data: root.join("local"),
            app_dir: root.join("app"),
            override_dir: None,
        }
    }

    #[test]
    fn a_choice_that_cannot_be_read_opens_no_other_folder() {
        let folder = tempfile::tempdir().unwrap();
        let places = locations(folder.path());
        assert_eq!(places.check_choice(), Ok(None));
        let chosen = tempfile::tempdir().unwrap();
        places.set_preferred_data_dir(Some(chosen.path())).unwrap();
        assert_eq!(places.check_choice(), Ok(None));
        fs::write(places.profile(), "{\"data").unwrap();
        assert!(places.check_choice().unwrap().is_some());
        assert_eq!(places.check_choice(), Ok(None), "it is explained once");
        // Reading a folder fails like reading a file that another program has open.
        fs::create_dir(places.profile()).unwrap();
        assert!(places.check_choice().is_err());
    }

    #[test]
    fn old_data_is_copied_once() {
        let folder = tempfile::tempdir().unwrap();
        let places = locations(folder.path());
        let legacy = places.app_dir.join(FOLDER);
        fs::create_dir_all(legacy.join("themes")).unwrap();
        fs::write(legacy.join("saved_accounts.json"), "{}").unwrap();
        fs::write(legacy.join("themes/a"), "x").unwrap();

        let (active, warning) = places.initialize();
        assert_eq!((active.clone(), warning), (places.default_data_dir(), None));
        assert!(active.join("saved_accounts.json").exists() && active.join("themes/a").exists());
        assert!(legacy.exists(), "the original stays");

        fs::remove_dir_all(&active).unwrap();
        assert_eq!(places.initialize(), (active.clone(), None));
        assert!(!active.exists(), "deleted data does not come back");
    }

    #[test]
    fn chosen_folder_is_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let places = locations(folder.path());
        let chosen = folder.path().join("mine");
        assert!(places.set_preferred_data_dir(Some(&chosen)).is_err(), "it does not exist");
        fs::create_dir(&chosen).unwrap();
        places.set_preferred_data_dir(Some(&chosen)).unwrap();
        assert_eq!(places.initialize().0, chosen);
        places.set_preferred_data_dir(None).unwrap();
        assert_eq!(places.resolve(), places.default_data_dir());
        let error = places.set_preferred_data_dir(Some(&places.local_app_data)).unwrap_err();
        assert_eq!(error, "Choose a dedicated profile folder.");
    }

    #[test]
    fn data_dir_argument_forms() {
        let run = |list: &[&str]| {
            let (rest, found) = take_data_dir_argument(list.iter().map(OsString::from));
            (rest.join(&OsString::from(" ")), found)
        };
        assert_eq!(run(&["--data-dir", "C:\\x", "--smoke-test"]), ("--smoke-test".into(), Some("C:\\x".into())));
        assert_eq!(run(&["--data-dir=y"]), ("".into(), Some("y".into())));
        assert_eq!(run(&["a", "--data-dir"]), ("a".into(), None));
    }

    #[test]
    fn paths_are_cleaned() {
        let root = env::current_dir().unwrap();
        assert_eq!(absolute("a/./b/../c"), root.join("a").join("c"));
        assert_eq!(expand("100% $"), PathBuf::from("100% $"));
    }
}
