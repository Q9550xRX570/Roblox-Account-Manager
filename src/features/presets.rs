//! Accounts and the game they join together, started with one click. Saved in `presets.json`.

use std::io;
use std::path::Path;

use serde_json::{Value, json};

use crate::core::file::Stored;
use crate::core::json::text;

/// More would not fit into the menu.
pub const MOST: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    /// Names of the accounts, in the order they are started. Some may have been removed meanwhile.
    pub accounts: Vec<String>,
    /// Empty when the private server names the game. The home page of Roblox opens when both are empty.
    pub place_id: String,
    pub private_server: String,
}

impl Preset {
    fn read(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let field = |key: &str| text(object, key).trim().to_owned();
        let accounts = object.get("accounts").and_then(Value::as_array).into_iter().flatten();
        let preset = Self {
            name: field("name"),
            accounts: accounts.filter_map(Value::as_str).map(str::to_owned).collect(),
            place_id: field("place_id"),
            private_server: field("private_server"),
        };
        (!preset.name.is_empty()).then_some(preset)
    }

    /// Upper and lower case do not make another preset.
    fn is(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.trim().to_lowercase()
    }
}

/// `presets.json`, in the order they were made
pub struct Presets(Stored<Vec<Preset>>);

impl Presets {
    pub fn open(data_dir: &Path) -> Self {
        Self(Stored::open(
            data_dir.join("presets.json"),
            ".presets.",
            |value| Some(value.as_array()?.iter().filter_map(Preset::read).collect()),
            |presets| {
                let write = |preset: &Preset| {
                    json!({
                        "name": preset.name,
                        "accounts": preset.accounts,
                        "place_id": preset.place_id,
                        "private_server": preset.private_server,
                    })
                };
                presets.iter().map(write).collect()
            },
        ))
    }

    pub fn list(&self) -> Vec<Preset> {
        self.0.get()
    }

    pub fn find(&self, name: &str) -> Option<Preset> {
        self.0.with(|presets| presets.iter().find(|preset| preset.is(name)).cloned())
    }

    /// Replaces the preset with the same name, at its place in the list.
    pub fn save(&self, preset: Preset) -> io::Result<()> {
        self.0.change(|presets| match presets.iter_mut().find(|known| known.is(&preset.name)) {
            Some(known) => *known = preset,
            None => presets.push(preset),
        })
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        self.0.change(|presets| presets.retain(|preset| !preset.is(name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, place_id: &str) -> Preset {
        let accounts = vec!["B".into(), "A".into()];
        Preset { name: name.into(), accounts, place_id: place_id.into(), private_server: "code".into() }
    }

    #[test]
    fn presets_are_kept_in_their_order() {
        let folder = tempfile::tempdir().unwrap();
        let presets = Presets::open(folder.path());
        for (name, place) in [("Farm", "1"), ("Trade", "2"), ("farm", "3")] {
            presets.save(preset(name, place)).unwrap();
        }
        let presets = Presets::open(folder.path());
        assert_eq!(presets.list(), [preset("farm", "3"), preset("Trade", "2")]);
        assert_eq!(presets.find(" TRADE "), Some(preset("Trade", "2")));
        presets.remove("FARM").unwrap();
        assert_eq!(Presets::open(folder.path()).list(), [preset("Trade", "2")]);
    }

    #[test]
    fn strange_entries_are_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let text = r#"[5, {"name": " "}, {"accounts": ["A"]}, {"name": "x", "accounts": ["A", 7], "place_id": null}]"#;
        std::fs::write(folder.path().join("presets.json"), text).unwrap();
        let expected = Preset { name: "x".into(), accounts: vec!["A".into()], ..Preset::default() };
        assert_eq!(Presets::open(folder.path()).list(), [expected]);
    }
}
