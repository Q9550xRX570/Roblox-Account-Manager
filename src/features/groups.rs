//! Account groups, saved in `groups.json`.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::core::file::Stored;

#[derive(Clone, Debug, Default, PartialEq)]
struct Data {
    names: Vec<String>,
    /// Account name to group name, in the order of the file.
    assignments: Map<String, Value>,
}

pub struct Groups(Stored<Data>);

impl Groups {
    pub fn open(data_dir: &Path) -> Self {
        fn read(value: Value) -> Option<Data> {
            let names = value.as_object()?.get("groups").and_then(Value::as_array);
            let names = names
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let assignments = value["assignments"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            Some(Data { names, assignments })
        }
        Self(Stored::open(
            data_dir.join("groups.json"),
            ".groups.",
            read,
            |data| json!({"groups": data.names, "assignments": data.assignments}),
        ))
    }

    pub fn version(&self) -> u64 {
        self.0.version()
    }

    pub fn names(&self) -> Vec<String> {
        self.0.with(|data| data.names.clone())
    }

    pub fn of(&self, username: &str) -> Option<String> {
        self.0
            .with(|data| data.assignments.get(username)?.as_str().map(str::to_owned))
    }

    pub fn assignments(&self) -> HashMap<String, String> {
        self.0.with(|data| {
            let assigned = data.assignments.iter();
            assigned
                .filter_map(|(user, group)| Some((user.clone(), group.as_str()?.to_owned())))
                .collect()
        })
    }

    pub fn assign(&self, username: &str, group: Option<&str>) -> io::Result<()> {
        self.0.change(|data| match group {
            Some(group) => {
                data.assignments.insert(username.to_owned(), group.into());
            }
            None => {
                data.assignments.shift_remove(username);
            }
        })
    }

    /// Returns whether the group is new.
    pub fn create(&self, name: &str) -> io::Result<bool> {
        let name = name.trim();
        self.0.change(|data| {
            let new = !name.is_empty() && !data.names.iter().any(|known| known == name);
            if new {
                data.names.push(name.to_owned());
            }
            new
        })
    }

    pub fn delete(&self, name: &str) -> io::Result<()> {
        self.0.change(|data| {
            data.names.retain(|known| known != name);
            data.assignments.retain(|_, group| group != name);
        })
    }

    pub fn rename(&self, old: &str, new: &str) -> io::Result<bool> {
        let new = new.trim();
        self.0.change(|data| {
            if new.is_empty() || new == old || data.names.iter().any(|known| known == new) {
                return false;
            }
            let Some(name) = data.names.iter_mut().find(|known| *known == old) else {
                return false;
            };
            *name = new.to_owned();
            for group in data.assignments.values_mut().filter(|group| *group == old) {
                *group = new.into();
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_saved_with_their_accounts() {
        let folder = tempfile::tempdir().unwrap();
        let groups = Groups::open(folder.path());
        assert!(groups.create(" Main ").unwrap());
        assert!(!groups.create("Main").unwrap() && !groups.create(" ").unwrap());
        groups.create("Alts").unwrap();
        groups.assign("a", Some("Main")).unwrap();
        groups.assign("b", Some("Alts")).unwrap();
        assert!(!groups.rename("Main", "Alts").unwrap());
        assert!(groups.rename("Main", "Farm").unwrap());

        let groups = Groups::open(folder.path());
        assert_eq!(groups.names(), ["Farm", "Alts"]);
        assert_eq!(groups.of("a").as_deref(), Some("Farm"));
        groups.delete("Farm").unwrap();
        groups.assign("b", None).unwrap();
        assert!(groups.assignments().is_empty());
        assert_eq!(groups.names(), ["Alts"]);
    }
}
