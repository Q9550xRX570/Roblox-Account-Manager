//! Shortcuts for the start menu and for starting with Windows.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::core::{Failure, Outcome};
use super::start_request;
use crate::platform::files::{Shortcut, create_shortcut, desktop};
use crate::platform::security::quote;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    StartMenu,
    /// Everything in this folder is opened when the user signs in.
    Startup,
}

impl Place {
    fn name(self) -> &'static str {
        if self == Self::Startup { "Startup" } else { "Start Menu" }
    }

    fn code(self, problem: &str) -> String {
        let name = if self == Self::Startup { "STARTUP" } else { "START_MENU" };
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
            ["Microsoft", "Windows", "Start Menu", "Programs"].iter().fold(PathBuf::from(folder), |path, name| path.join(name))
        });
        Self { programs, data_dir: data_dir.to_owned() }
    }

    fn path(&self, place: Place) -> Option<PathBuf> {
        let programs = self.programs.as_ref()?;
        Some(match place {
            Place::StartMenu => programs.join("Roblox Account Manager.lnk"),
            Place::Startup => programs.join("Startup").join("Roblox Account Manager.lnk"),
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
        let result = if on { self.create(place, &path) } else { remove(&path) };
        result.map_err(|error| {
            let (code, done, message) = if on {
                let message = format!("Windows could not create the Roblox Account Manager {name} shortcut.");
                ("SHORTCUT_CREATE_FAILED", "Created", message)
            } else {
                let message = format!("The Roblox Account Manager {name} shortcut could not be removed.");
                ("SHORTCUT_REMOVE_FAILED", "Removed", message)
            };
            Failure::new(&place.code(code), format!("{name} Shortcut Could Not Be {done}"), message)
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
            Place::Startup => "Start Roblox Account Manager with Windows",
        };
        let target = std::env::current_exe()?;
        // Without an own icon Windows shows the one of the program.
        let icon = icon.is_file().then_some(icon.as_path());
        create_shortcut(path, &Shortcut { target: &target, arguments: "", description, icon })?;
        if path.is_file() { Ok(()) } else { Err(io::Error::other("Windows did not create the file.")) }
    }
}

/// A name Windows allows for a file.
fn file_name(name: &str) -> String {
    let allowed = |letter: char| !letter.is_control() && !r#"<>:"/\|?*"#.contains(letter);
    let name: String = name.chars().map(|letter| if allowed(letter) { letter } else { ' ' }).collect();
    let name = name.trim().trim_end_matches('.').trim();
    if name.is_empty() { "Preset".into() } else { name.into() }
}

/// Puts a shortcut that starts a preset on the desktop. Returns its name.
pub fn create_for_preset(data_dir: &Path, preset: &str) -> Outcome<String> {
    let failed = |error: io::Error| {
        let text = "Windows could not create the shortcut on the desktop.";
        Failure::new("PRESET_SHORTCUT_FAILED", "Shortcut Could Not Be Created", text).detail(error)
    };
    let folder = desktop().ok_or_else(|| failed(io::Error::other("The desktop was not found.")))?;
    preset_shortcut(&folder, data_dir, preset).map_err(failed)
}

fn preset_shortcut(folder: &Path, data_dir: &Path, preset: &str) -> io::Result<String> {
    let name = format!("{} (Roblox)", file_name(preset));
    let path = folder.join(format!("{name}.lnk"));
    let target = std::env::current_exe()?;
    let icon = data_dir.join("icon.ico");
    let icon = icon.is_file().then_some(icon.as_path());
    let arguments = format!("{} {}", start_request::OPTION, quote(preset));
    let description = "Start this preset with Roblox Account Manager";
    create_shortcut(&path, &Shortcut { target: &target, arguments: &arguments, description, icon })?;
    if path.is_file() { Ok(name) } else { Err(io::Error::other("Windows did not create the file.")) }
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
        let shortcuts =
            Shortcuts { programs: Some(folder.path().join("Programs")), data_dir: folder.path().to_owned() };
        for place in [Place::StartMenu, Place::Startup] {
            assert!(!shortcuts.exists(place));
            assert_eq!(shortcuts.set(place, false), Ok(()));
            assert_eq!(shortcuts.set(place, true), Ok(()));
            assert!(shortcuts.exists(place));
        }
        assert_eq!(shortcuts.set(Place::StartMenu, false), Ok(()));
        assert!(!shortcuts.exists(Place::StartMenu) && shortcuts.exists(Place::Startup));

        let nowhere = Shortcuts { programs: None, data_dir: folder.path().to_owned() };
        assert_eq!(nowhere.set(Place::Startup, true).unwrap_err().code, "STARTUP_FOLDER_UNAVAILABLE");
        let blocked = Shortcuts { programs: Some(folder.path().join("Programs/Startup/Roblox Account Manager.lnk")), ..nowhere };
        assert_eq!(blocked.set(Place::StartMenu, true).unwrap_err().code, "START_MENU_SHORTCUT_CREATE_FAILED");
    }

    #[test]
    fn names_of_presets_arrive_unchanged() {
        assert_eq!(quote(r"Farm \"), r#""Farm \\""#);
    }

    #[test]
    fn a_preset_gets_a_shortcut() {
        let folder = tempfile::tempdir().unwrap();
        let name = preset_shortcut(folder.path(), folder.path(), "Pets: \"all\"").unwrap();
        assert_eq!(name, "Pets   all (Roblox)");
        #[cfg(not(windows))]
        {
            let text = fs::read_to_string(folder.path().join(format!("{name}.lnk"))).unwrap();
            assert!(text.ends_with(r#" --preset "Pets: \"all\"""#), "{text}");
        }
        assert_eq!(file_name("..."), "Preset");
    }
}
