//! Shortcuts for the start menu and for starting with Windows.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::{Failure, Outcome};
use crate::platform::files::{Shortcut, create_shortcut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    StartMenu,
    /// Everything in this folder is opened when the user signs in.
    Startup,
}

impl Place {
    fn name(self) -> &'static str {
        if self == Self::Startup {
            "Startup"
        } else {
            "Start Menu"
        }
    }

    fn code(self, problem: &str) -> String {
        let name = if self == Self::Startup {
            "STARTUP"
        } else {
            "START_MENU"
        };
        format!("{name}_{problem}")
    }
}

pub struct Shortcuts {
    /// The folder of the start menu with the programs.
    programs: Option<PathBuf>,
    data_dir: PathBuf,
}

impl Shortcuts {
    pub fn new(data_dir: &Path) -> Self {
        let folder = std::env::var_os("APPDATA").filter(|folder| !folder.is_empty());
        let programs = folder.map(|folder| {
            ["Microsoft", "Windows", "Start Menu", "Programs"]
                .iter()
                .fold(PathBuf::from(folder), |path, name| path.join(name))
        });
        Self {
            programs,
            data_dir: data_dir.to_owned(),
        }
    }

    fn path(&self, place: Place) -> Option<PathBuf> {
        let programs = self.programs.as_ref()?;
        Some(match place {
            Place::StartMenu => programs.join("Roblox Account Manager.lnk"),
            Place::Startup => programs.join("Startup").join("Evanovar RAM.lnk"),
        })
    }

    pub fn exists(&self, place: Place) -> bool {
        self.path(place).is_some_and(|path| path.is_file())
    }

    /// Creates or removes a shortcut.
    pub fn set(&self, place: Place, on: bool) -> Outcome {
        let name = place.name();
        let Some(path) = self.path(place) else {
            return Err(Failure::new(
                &place.code("FOLDER_UNAVAILABLE"),
                format!("{name} Folder Unavailable"),
                format!("The current Windows user's {name} folder could not be found."),
            ));
        };
        let result = if on {
            self.create(place, &path)
        } else {
            remove(&path)
        };
        result.map_err(|error| {
            let (code, done, message) = if on {
                let message = format!("Windows could not create the Evanovar RAM {name} shortcut.");
                ("SHORTCUT_CREATE_FAILED", "Created", message)
            } else {
                let message = format!("The Evanovar RAM {name} shortcut could not be removed.");
                ("SHORTCUT_REMOVE_FAILED", "Removed", message)
            };
            Failure::new(
                &place.code(code),
                format!("{name} Shortcut Could Not Be {done}"),
                message,
            )
            .detail(format!("{error}\nShortcut: {}", path.display()))
        })
    }

    fn create(&self, place: Place, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let icon = self.data_dir.join("icon.ico");
        let description = match place {
            Place::StartMenu => "Roblox Account Manager",
            Place::Startup => "Start Evanovar RAM with Windows",
        };
        let target = std::env::current_exe()?;
        // Without an own icon Windows shows the one of the program.
        let icon = icon.is_file().then_some(icon.as_path());
        create_shortcut(
            path,
            &Shortcut {
                target: &target,
                description,
                icon,
            },
        )?;
        if path.is_file() {
            Ok(())
        } else {
            Err(io::Error::other("Windows did not create the file."))
        }
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_come_and_go() {
        let folder = tempfile::tempdir().unwrap();
        let shortcuts = Shortcuts {
            programs: Some(folder.path().join("Programs")),
            data_dir: folder.path().to_owned(),
        };
        for place in [Place::StartMenu, Place::Startup] {
            assert!(!shortcuts.exists(place));
            assert_eq!(shortcuts.set(place, false), Ok(()));
            assert_eq!(shortcuts.set(place, true), Ok(()));
            assert!(shortcuts.exists(place));
        }
        assert_eq!(shortcuts.set(Place::StartMenu, false), Ok(()));
        assert!(!shortcuts.exists(Place::StartMenu) && shortcuts.exists(Place::Startup));

        let nowhere = Shortcuts {
            programs: None,
            data_dir: folder.path().to_owned(),
        };
        assert_eq!(
            nowhere.set(Place::Startup, true).unwrap_err().code,
            "STARTUP_FOLDER_UNAVAILABLE"
        );
        let blocked = Shortcuts {
            programs: Some(folder.path().join("Programs/Startup/Evanovar RAM.lnk")),
            ..nowhere
        };
        assert_eq!(
            blocked.set(Place::StartMenu, true).unwrap_err().code,
            "START_MENU_SHORTCUT_CREATE_FAILED"
        );
    }
}
