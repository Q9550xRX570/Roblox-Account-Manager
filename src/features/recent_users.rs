//! Users that were joined before.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::core::file::Stored;

const MOST: usize = 10;

/// `recent_users.json`, newest first
pub struct RecentUsers(Stored<Vec<String>>);

impl RecentUsers {
    pub fn open(data_dir: &Path) -> Self {
        let read = |data: Value| {
            let names = data.as_array()?.iter().filter_map(Value::as_str).map(str::trim);
            Some(names.filter(|name| !name.is_empty()).take(MOST).map(str::to_owned).collect())
        };
        Self(Stored::open(data_dir.join("recent_users.json"), ".recent_users.", read, |names| {
            names.iter().cloned().collect()
        }))
    }

    pub fn list(&self) -> Vec<String> {
        self.0.get()
    }

    /// Entries over the limit are forgotten.
    pub fn add(&self, name: &str) -> io::Result<()> {
        self.0.change(|names| {
            // Roblox does not care about capital letters either.
            names.retain(|other| !other.eq_ignore_ascii_case(name));
            names.insert(0, name.to_owned());
            names.truncate(MOST);
        })
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        self.0.change(|names| names.retain(|other| other != name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_user_is_first_and_nobody_is_there_twice() {
        let folder = tempfile::tempdir().unwrap();
        let users = RecentUsers::open(folder.path());
        for index in 0..12 {
            users.add(&format!("User{index}")).unwrap();
        }
        users.add("user5").unwrap();
        users.remove("User11").unwrap();
        let expected = ["user5", "User10", "User9", "User8", "User7", "User6", "User4", "User3", "User2"];
        assert_eq!(users.list(), expected);
        assert_eq!(RecentUsers::open(folder.path()).list(), expected);
    }
}
