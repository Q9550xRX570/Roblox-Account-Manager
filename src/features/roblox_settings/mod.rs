//! Changes the settings of Roblox itself, once or before every launch.
//!
//! The wanted values are kept in a profile of this program, because Roblox writes its own
//! file again and again.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use crate::core::json::{text, truthy};
use crate::core::{Failure, Outcome, Settings, atomic, paths};
use crate::say;

mod file;
mod values;

use file::SettingsFile;

const PROFILE: &str = "RobloxSettings.json";
const PATH_KEY: &str = "roblox_settings_path";
const AUTO_APPLY: &str = "advanced_auto_apply";
/// Whether this program made the file of Roblox read-only.
const LOCKED: &str = "lock_owned";

type Profile = Map<String, Value>;

/// One setting of Roblox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub key: String,
    pub kind: String,
    /// The value the user wants.
    pub value: String,
    /// The value in the file of Roblox.
    pub current: String,
}

impl Setting {
    pub fn is_pending(&self) -> bool {
        self.value != self.current
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Sorted by name.
    pub settings: Vec<Setting>,
    pub auto_apply: bool,
}

pub struct RobloxSettings {
    settings: Settings,
    profile: PathBuf,
    default_path: PathBuf,
    /// Only one change at a time.
    turn: Mutex<()>,
}

fn flag(profile: &Profile, key: &str) -> bool {
    profile.get(key).is_some_and(truthy)
}

/// The value the user wants for a setting.
fn wanted<'a>(profile: &'a Profile, key: &str) -> Option<&'a str> {
    profile.get("settings")?.get(key)?.get("value")?.as_str()
}

/// The file of the player in the folder of Roblox. The number grows when Roblox changes the format, older files stay.
fn newest_file(folder: &Path) -> PathBuf {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let number = |name: &str| name.strip_prefix("GlobalBasicSettings_")?.strip_suffix(".xml")?.parse::<u32>().ok();
    let newest = files.filter_map(|file| number(file.file_name().to_str()?)).max().unwrap_or(13);
    folder.join(format!("GlobalBasicSettings_{newest}.xml"))
}

fn same_file(first: &Path, second: &Path) -> bool {
    let [first, second] = [first, second].map(|path| paths::absolute(path).to_string_lossy().into_owned());
    first == second || cfg!(windows) && first.to_lowercase() == second.to_lowercase()
}

fn locked_failure(title: &str, message: &str, path: &Path, error: &std::io::Error) -> Failure {
    Failure::new("ROBLOX_SETTINGS_ATTRIBUTE_FAILED", title, message)
        .detail(format!("Path: {}\n{error}", path.display()))
}

fn state(file: &SettingsFile, profile: &Profile) -> State {
    let mut settings: Vec<Setting> = file
        .entries
        .iter()
        .map(|entry| Setting {
            key: entry.key.clone(),
            kind: entry.kind.clone(),
            value: wanted(profile, &entry.key).unwrap_or(&entry.value).to_owned(),
            current: entry.value.clone(),
        })
        .collect();
    settings.sort_by_key(|setting| setting.key.to_lowercase());
    State { settings, auto_apply: flag(profile, AUTO_APPLY) }
}

impl RobloxSettings {
    pub fn new(data_dir: &Path, settings: Settings) -> Self {
        let default_path = newest_file(&paths::local_app_data().join("Roblox"));
        Self { settings, profile: data_dir.join(PROFILE), default_path, turn: Mutex::default() }
    }

    fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The file in which Roblox keeps its settings.
    pub fn path(&self) -> PathBuf {
        let custom = self.settings.text(PATH_KEY);
        if custom.trim().is_empty() { self.default_path.clone() } else { custom.into() }
    }

    fn read_saved(&self) -> std::io::Result<Option<Profile>> {
        let Some(bytes) = atomic::read(&self.profile)? else { return Ok(None) };
        let Ok(Value::Object(profile)) = serde_json::from_slice(&bytes) else { return Ok(None) };
        Ok(profile.get("settings").is_some_and(Value::is_object).then_some(profile))
    }

    fn saved(&self) -> Option<Profile> {
        self.read_saved().ok().flatten()
    }

    fn save(&self, profile: &Profile) -> Outcome {
        // A file that cannot be read right now still holds the values of the user.
        let written = self.read_saved().and_then(|saved| {
            if saved.as_ref() == Some(profile) {
                return Ok(());
            }
            let value = Value::Object(profile.clone());
            atomic::write_json(&self.profile, &value, ".RobloxSettings.json.", false)
        });
        written.map_err(|error| {
            Failure::new(
                "ROBLOX_PROFILE_WRITE_FAILED",
                "Roblox Settings Profile Could Not Be Saved",
                "The local Roblox settings profile could not be saved.",
            )
            .detail(format!("Path: {}\n{error}", self.profile.display()))
        })
    }

    /// The file a profile was made for.
    fn source(&self, profile: &Profile) -> PathBuf {
        let source = profile.get("source").and_then(Value::as_object).map_or("", |source| text(source, "path"));
        if source.is_empty() { self.default_path.clone() } else { source.into() }
    }

    /// The profile for the current contents of the file. `replace` forgets the values that
    /// were not applied.
    fn merged(&self, file: &SettingsFile, old: Option<Profile>, replace: bool) -> Profile {
        let moved = old.as_ref().is_some_and(|old| !same_file(&self.source(old), &file.path));
        let replace = replace || moved || old.is_none();
        let old = old.unwrap_or_default();
        // Older versions kept these two in the settings of the program.
        let legacy = |key: &str| self.settings.flag(key, false);
        let auto_apply = old.get(AUTO_APPLY).or_else(|| old.get("auto_apply"));
        let auto_apply = auto_apply.map_or_else(|| legacy("roblox_settings_auto_apply"), truthy);
        let locked = old.get(LOCKED).map_or_else(|| legacy("roblox_settings_lock_owned"), truthy) && !moved;

        let captured = old.get("source").and_then(|source| source.get("captured_at")).and_then(Value::as_str);
        let captured = captured.filter(|time| !time.is_empty() && !replace).map_or_else(
            || Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false),
            str::to_owned,
        );
        let settings: Map<String, Value> = file
            .entries
            .iter()
            .map(|entry| {
                // Older versions kept changes that were not applied apart.
                let pending = || old.get("advanced_pending")?.get(&entry.key)?.get("value")?.as_str();
                let value = wanted(&old, &entry.key).map(|value| pending().unwrap_or(value)).filter(|_| !replace);
                let setting = json!({
                    "name": entry.key,
                    "type": entry.kind,
                    "xml_type": entry.kind,
                    "path": entry.path,
                    "editable": true,
                    "value": value.unwrap_or(&entry.value),
                    "source_value": entry.value,
                });
                (entry.key.clone(), setting)
            })
            .collect();
        let mut profile = json!({
            "version": 3,
            AUTO_APPLY: auto_apply,
            LOCKED: locked,
            "source": { "path": file.path.to_string_lossy(), "xml_hash": file.hash, "captured_at": captured },
            "settings": settings,
        });
        if let Some(basic) = old.get("basic").filter(|_| !moved) {
            profile["basic"] = basic.clone();
        }
        match profile {
            Value::Object(profile) => profile,
            _ => Profile::new(),
        }
    }

    fn open(&self, replace: bool) -> Outcome<(SettingsFile, Profile)> {
        let file = SettingsFile::read(&self.path())?;
        let profile = self.merged(&file, self.saved(), replace);
        self.save(&profile)?;
        Ok((file, profile))
    }

    /// The settings with the changes that were not applied yet.
    pub fn load(&self) -> Outcome<State> {
        let _turn = self.turn();
        self.open(false).map(|(file, profile)| state(&file, &profile))
    }

    /// Takes all values from the file again.
    pub fn reload(&self) -> Outcome<State> {
        let _turn = self.turn();
        self.open(true).map(|(file, profile)| state(&file, &profile))
    }

    /// The profile without reading the file of Roblox, when that is possible.
    fn profile(&self) -> Outcome<Profile> {
        match self.saved() {
            Some(profile) if same_file(&self.source(&profile), &self.path()) => Ok(profile),
            _ => self.open(false).map(|(_, profile)| profile),
        }
    }

    /// Keeps a value until it is applied. Returns it in the form that is saved.
    pub fn change(&self, key: &str, value: &str) -> Outcome<String> {
        let _turn = self.turn();
        let mut profile = self.profile()?;
        let entry = profile.get_mut("settings").and_then(|settings| settings.get_mut(key)?.as_object_mut());
        let entry = entry.ok_or_else(|| {
            let message = format!("The setting '{key}' could not be found.");
            Failure::new("ROBLOX_SETTING_NOT_FOUND", "Roblox Setting Not Found", message)
                .detail(format!("Profile: {}", self.profile.display()))
        })?;
        let value = values::checked(key, text(entry, "xml_type"), value)?;
        entry.insert("value".into(), value.clone().into());
        self.save(&profile)?;
        Ok(value)
    }

    /// Writes the values into the file. `keep` protects them from Roblox afterwards.
    fn write(&self, file: SettingsFile, mut profile: Profile, all: bool, keep: bool) -> Outcome<State> {
        let mut changes = Vec::new();
        for entry in file.entries.iter().filter(|_| all) {
            let value = wanted(&profile, &entry.key).unwrap_or(&entry.value);
            if value != entry.value {
                let value = values::checked(&entry.key, &entry.kind, value)?;
                changes.push((entry.key.clone(), value));
            }
        }
        changes.retain(|(key, value)| file.entry(key).is_some_and(|entry| entry.value != *value));

        let locked = flag(&profile, LOCKED);
        let read_only = keep || file.read_only && !locked;
        let locked = keep && (locked || !file.read_only);
        let unchanged = changes.is_empty() && read_only == file.read_only;
        let file = if unchanged { file } else { file.write(&changes, read_only)? };

        profile.insert(LOCKED.into(), locked.into());
        profile["source"]["xml_hash"] = file.hash.clone().into();
        for entry in &file.entries {
            if let Some(setting) = profile["settings"].get_mut(&entry.key) {
                setting["source_value"] = entry.value.clone().into();
            }
        }
        self.save(&profile)?;
        Ok(state(&file, &profile))
    }

    /// Writes all changed values into the file of Roblox.
    pub fn apply(&self) -> Outcome<State> {
        let _turn = self.turn();
        let (file, profile) = self.open(false)?;
        let keep = flag(&profile, AUTO_APPLY);
        self.write(file, profile, true, keep)
    }

    /// Writes some values at once without remembering them. Settings the file does not have are left out.
    pub fn set_now(&self, values: &[(&str, String)]) -> Outcome {
        let _turn = self.turn();
        let file = SettingsFile::read(&self.path())?;
        let mut changes = Vec::new();
        for (key, value) in values {
            if let Some(entry) = file.entry(key).filter(|entry| entry.value != *value) {
                changes.push((entry.key.clone(), values::checked(key, &entry.kind, value)?));
            }
        }
        if changes.is_empty() { Ok(()) } else { file.write(&changes, file.read_only).map(drop) }
    }

    /// A value in the file of Roblox right now.
    pub fn value_now(&self, key: &str) -> Option<String> {
        let _turn = self.turn();
        SettingsFile::read(&self.path()).ok()?.entry(key).map(|entry| entry.value.clone())
    }

    /// Whether [`apply_saved`](Self::apply_saved) has something to do.
    pub fn is_used(&self) -> bool {
        match self.saved() {
            Some(profile) => flag(&profile, AUTO_APPLY) || flag(&profile, LOCKED),
            None => ["roblox_settings_auto_apply", "roblox_settings_lock_owned"]
                .iter()
                .any(|key| self.settings.flag(key, false)),
        }
    }

    /// Writes the values when the user wants that for every launch. Belongs before a launch
    /// and to the start of the program.
    pub fn apply_saved(&self) -> Outcome<Option<State>> {
        let _turn = self.turn();
        if !self.is_used() {
            return Ok(None);
        }
        let (file, profile) = self.open(false)?;
        let on = flag(&profile, AUTO_APPLY);
        self.write(file, profile, on, on).map(Some)
    }

    /// Lets Roblox change its file again.
    fn unlock(&self, profile: &mut Profile) -> Outcome {
        let path = self.path();
        if flag(profile, LOCKED) && path.is_file() {
            file::set_read_only(&path, false).map_err(|error| {
                let title = "Roblox Settings File Could Not Be Unlocked";
                let message = "Windows did not allow the Roblox settings file to be made writable.";
                locked_failure(title, message, &path, &error)
            })?;
        }
        profile.insert(LOCKED.into(), false.into());
        Ok(())
    }

    pub fn set_auto_apply(&self, on: bool) -> Outcome {
        let _turn = self.turn();
        let mut profile = self.profile()?;
        if !on {
            self.unlock(&mut profile)?;
        }
        profile.insert(AUTO_APPLY.into(), on.into());
        self.save(&profile)
    }

    /// Undoes the protection of the file. At the end of the program.
    pub fn release(&self) -> Outcome {
        let _turn = self.turn();
        match self.saved() {
            Some(mut profile) if flag(&profile, LOCKED) => {
                self.unlock(&mut profile)?;
                self.save(&profile)
            }
            _ => Ok(()),
        }
    }

    /// Uses another file. Returns whether it is really another one.
    pub fn set_path(&self, path: &Path) -> Outcome<bool> {
        let _turn = self.turn();
        if !path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("xml")) {
            return Err(Failure::new(
                "ROBLOX_SETTINGS_PATH_INVALID",
                "Invalid Roblox Settings Path",
                "Select a Roblox settings XML file.",
            ));
        }
        SettingsFile::read(path)?;
        let before = self.path();
        if same_file(&before, path) {
            return Ok(false);
        }
        // The protection of the last file ends with its use.
        let locked = self.saved().is_some_and(|old| flag(&old, LOCKED) && same_file(&self.source(&old), &before));
        let locked = locked && std::fs::metadata(&before).is_ok_and(|file| file.permissions().readonly());
        let saved = (|| {
            if locked {
                file::set_read_only(&before, false)?;
            }
            self.settings.save(PATH_KEY, path.to_string_lossy().into_owned())
        })();
        saved.map(|_| true).map_err(|error| {
            if locked && let Err(error) = file::set_read_only(&before, true) {
                say!("[ERROR] Could not restore the previous settings lock: {error}");
            }
            Failure::new(
                "ROBLOX_SETTINGS_CONFIG_WRITE_FAILED",
                "Roblox Settings Location Could Not Be Saved",
                "The settings location could not be changed. Check file permissions and try again.",
            )
            .detail(error.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn text_with(volume: &str) -> String {
        format!(
            "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties>\
             <float name=\"MasterVolume\">{volume}</float><int name=\"FramerateCap\">60</int>\
             <bool name=\"Fullscreen\">true</bool></Properties></Item></roblox>"
        )
    }

    /// The default file has the volume 0.8, `other.xml` 0.6.
    fn service(folder: &Path) -> RobloxSettings {
        let mut service = RobloxSettings::new(&folder.join("data"), Settings::new(&folder.join("data")));
        service.default_path = folder.join("default.xml");
        fs::write(&service.default_path, text_with("0.8")).unwrap();
        fs::write(folder.join("other.xml"), text_with("0.6")).unwrap();
        service
    }

    fn volume(state: &State) -> &Setting {
        state.settings.iter().find(|setting| setting.key == "MasterVolume").unwrap()
    }

    fn is_locked(path: &Path) -> bool {
        fs::metadata(path).unwrap().permissions().readonly()
    }

    #[test]
    fn the_newest_file_of_roblox_is_used() {
        let folder = tempfile::tempdir().unwrap();
        let name = || newest_file(folder.path()).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(), "GlobalBasicSettings_13.xml");
        for file in ["9.xml", "13.xml", "14.xml", "20_Studio.xml", "15.xml.tmp"] {
            std::fs::write(folder.path().join(format!("GlobalBasicSettings_{file}")), "").unwrap();
        }
        assert_eq!(name(), "GlobalBasicSettings_14.xml");
        assert_eq!(newest_file(&folder.path().join("missing")).file_name().unwrap(), "GlobalBasicSettings_13.xml");
    }

    #[test]
    fn changes_wait_until_they_are_applied() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        let state = service.load().unwrap();
        let names: Vec<&str> = state.settings.iter().map(|setting| setting.key.as_str()).collect();
        assert_eq!(names, ["FramerateCap", "Fullscreen", "MasterVolume"]);
        assert!(state.settings.iter().all(|setting| !setting.is_pending()));

        assert_eq!(service.change("MasterVolume", " 0.25 ").unwrap(), "0.2");
        assert_eq!(service.change("Nothing", "1").unwrap_err().code, "ROBLOX_SETTING_NOT_FOUND");
        assert_eq!(service.change("FramerateCap", "x").unwrap_err().code, "ROBLOX_FRAMERATE_VALUE_INVALID");
        assert_eq!(fs::read_to_string(service.path()).unwrap(), text_with("0.8"));
        let state = service.load().unwrap();
        assert!(volume(&state).is_pending());
        assert_eq!((volume(&state).value.as_str(), volume(&state).current.as_str()), ("0.2", "0.8"));

        let state = service.apply().unwrap();
        assert!(!volume(&state).is_pending());
        assert_eq!(fs::read_to_string(service.path()).unwrap(), text_with("0.2"));
        assert!(!is_locked(&service.path()));

        // Roblox changed the value, the profile still has the wanted one.
        fs::write(service.path(), text_with("1")).unwrap();
        assert!(volume(&service.load().unwrap()).is_pending());
        assert_eq!(service.apply_saved().unwrap(), None);
        assert_eq!(volume(&service.reload().unwrap()).value, "1");
        assert!(!volume(&service.load().unwrap()).is_pending());
    }

    #[test]
    fn values_that_are_not_wanted_differently_stay() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        // Both would be changed or refused as new values.
        let text = text_with("0.800000012").replace("60", "9999");
        fs::write(service.path(), &text).unwrap();
        service.load().unwrap();
        service.change("Fullscreen", "false").unwrap();
        service.apply().unwrap();
        assert_eq!(fs::read_to_string(service.path()).unwrap(), text.replace("true", "false"));
    }

    #[test]
    fn automatic_values_are_protected_from_roblox() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        assert!(!service.is_used());
        service.change("MasterVolume", "0.3").unwrap();
        service.set_auto_apply(true).unwrap();
        assert!(service.is_used());
        let state = service.apply_saved().unwrap().unwrap();
        assert!(state.auto_apply);
        assert_eq!(fs::read_to_string(service.path()).unwrap(), text_with("0.3"));
        assert!(is_locked(&service.path()));
        service.apply_saved().unwrap();
        assert!(is_locked(&service.path()));

        service.release().unwrap();
        assert!(!is_locked(&service.path()));
        service.apply_saved().unwrap();
        service.set_auto_apply(false).unwrap();
        assert!(!is_locked(&service.path()) && !service.is_used());
    }

    #[test]
    fn a_protection_of_the_user_stays() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        file::set_read_only(&service.path(), true).unwrap();
        service.change("MasterVolume", "0.3").unwrap();
        service.apply().unwrap();
        assert!(is_locked(&service.path()));
        service.set_auto_apply(true).unwrap();
        service.apply_saved().unwrap();
        service.set_auto_apply(false).unwrap();
        service.release().unwrap();
        assert!(is_locked(&service.path()));
    }

    #[test]
    fn another_file_starts_with_its_own_values() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        let (first, other) = (service.path(), folder.path().join("other.xml"));
        service.change("MasterVolume", "0.1").unwrap();
        service.set_auto_apply(true).unwrap();
        service.apply_saved().unwrap();
        assert!(!service.set_path(&first).unwrap());
        assert!(is_locked(&first));

        assert_eq!(service.set_path(&folder.path().join("a.txt")).unwrap_err().code, "ROBLOX_SETTINGS_PATH_INVALID");
        assert_eq!(service.set_path(&folder.path().join("a.xml")).unwrap_err().code, "ROBLOX_SETTINGS_NOT_FOUND");
        assert!(service.set_path(&other).unwrap());
        assert!(!is_locked(&first) && !is_locked(&other));
        let state = service.load().unwrap();
        assert_eq!(volume(&state).value, "0.6");
        assert!(state.auto_apply);
        service.apply_saved().unwrap();
        assert!(is_locked(&other));
        assert_eq!(fs::read_to_string(&other).unwrap(), text_with("0.6"));
    }

    #[test]
    fn older_profiles_are_understood() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path());
        let old = json!({
            "auto_apply": true,
            "settings": { "MasterVolume": { "value": "0.4" }, "FramerateCap": { "value": "30" } },
            "advanced_pending": { "MasterVolume": { "value": "0.5" } },
            "basic": { "MasterVolume": { "enabled": true, "value": "0.1" } },
        });
        fs::create_dir_all(folder.path().join("data")).unwrap();
        fs::write(&service.profile, old.to_string()).unwrap();
        let state = service.load().unwrap();
        assert!(state.auto_apply);
        assert_eq!(volume(&state).value, "0.5");
        let saved = service.saved().unwrap();
        assert_eq!(saved["version"], 3);
        assert_eq!(saved["basic"], old["basic"]);
        assert_eq!(saved["settings"]["FramerateCap"]["source_value"], "60");
    }
}
