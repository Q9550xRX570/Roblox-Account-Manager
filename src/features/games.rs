//! Recently joined and favorite games.

use std::io;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::core::file::Stored;
use crate::core::json::text;
use crate::roblox::is_place_id;
use crate::say;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    pub place_id: String,
    pub name: String,
    pub private_server: String,
    /// Only known for favorites.
    pub universe_id: String,
}

/// Older files contain numbers as well.
fn field(object: &Map<String, Value>, key: &str) -> String {
    match object.get(key) {
        Some(Value::Number(number)) => number.to_string(),
        _ => text(object, key).to_owned(),
    }
}

impl Game {
    fn read(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let game = Self {
            place_id: field(object, "place_id"),
            name: field(object, "name"),
            private_server: field(object, "private_server"),
            universe_id: field(object, "universe_id"),
        };
        (!game.place_id.is_empty()).then_some(game)
    }

    fn is(&self, place_id: &str, private_server: &str) -> bool {
        self.place_id == place_id && self.private_server == private_server
    }
}

fn read_list(value: Value) -> Option<Vec<Game>> {
    Some(value.as_array()?.iter().filter_map(Game::read).collect())
}

/// `recent_games.json`, newest first
pub struct RecentGames(Stored<Vec<Game>>);

impl RecentGames {
    pub fn open(data_dir: &Path) -> Self {
        Self(Stored::open(
            data_dir.join("recent_games.json"),
            ".recent_games.",
            read_list,
            |games| {
                games
                    .iter()
                    .map(|game| {
                        json!({
                            "place_id": game.place_id,
                            "name": game.name,
                            "private_server": game.private_server,
                            "private": !game.private_server.is_empty(),
                        })
                    })
                    .collect()
            },
        ))
    }

    /// Entries over the limit are forgotten.
    pub fn version(&self) -> u64 {
        self.0.version()
    }

    pub fn list(&self, limit: usize) -> Vec<Game> {
        if let Err(error) = self.0.change(|games| games.truncate(limit)) {
            say!("[WARNING] Recent games history could not be trimmed: {error}");
        }
        self.0
            .with(|games| games.iter().take(limit).cloned().collect())
    }

    pub fn add(
        &self,
        place_id: &str,
        name: &str,
        private_server: &str,
        limit: usize,
    ) -> io::Result<()> {
        if place_id.is_empty() {
            return Ok(());
        }
        self.0.change(|games| {
            games.retain(|game| !game.is(place_id, private_server));
            games.insert(
                0,
                Game {
                    place_id: place_id.to_owned(),
                    name: name.to_owned(),
                    private_server: private_server.to_owned(),
                    universe_id: String::new(),
                },
            );
            games.truncate(limit);
        })
    }

    pub fn remove(&self, place_id: &str, private_server: &str) -> io::Result<()> {
        self.0
            .change(|games| games.retain(|game| !game.is(place_id, private_server)))
    }
}

/// `favorites.json`, newest first
pub struct Favorites(Stored<Vec<Game>>);

impl Favorites {
    pub fn open(data_dir: &Path) -> Self {
        Self(Stored::open(
            data_dir.join("favorites.json"),
            ".favorites.",
            read_list,
            |games| {
                games
                    .iter()
                    .map(|game| {
                        json!({
                            "place_id": game.place_id,
                            "name": game.name,
                            "private_server": game.private_server,
                            "universe_id": game.universe_id,
                        })
                    })
                    .collect()
            },
        ))
    }

    pub fn list(&self) -> Vec<Game> {
        self.0.get()
    }

    /// Adds a game at the top. A known one is moved there and keeps what is not given.
    pub fn add(&self, game: Game) -> io::Result<bool> {
        let game = Game {
            place_id: game.place_id.trim().to_owned(),
            private_server: game.private_server.trim().to_owned(),
            ..game
        };
        if !is_place_id(&game.place_id) {
            return Ok(false);
        }
        self.0.change(|games| {
            let known = games
                .iter()
                .position(|old| old.is(&game.place_id, &game.private_server));
            let old = known.map(|index| games.remove(index)).unwrap_or_default();
            let or = |new: String, old: String| if new.is_empty() { old } else { new };
            let name = or(or(game.name, old.name), game.place_id.clone());
            let universe_id = or(game.universe_id, old.universe_id);
            games.insert(
                0,
                Game {
                    name,
                    universe_id,
                    ..game
                },
            );
        })?;
        Ok(true)
    }

    /// Fills in what was looked up later. Returns whether something changed.
    pub fn update(&self, game: &Game) -> io::Result<bool> {
        self.0.change(|games| {
            let before = games.clone();
            for known in games
                .iter_mut()
                .filter(|known| known.is(&game.place_id, &game.private_server))
            {
                if !game.name.is_empty() {
                    known.name.clone_from(&game.name);
                }
                if !game.universe_id.is_empty() {
                    known.universe_id.clone_from(&game.universe_id);
                }
            }
            *games != before
        })
    }

    pub fn remove(&self, place_id: &str, private_server: &str) -> io::Result<()> {
        self.0
            .change(|games| games.retain(|game| !game.is(place_id, private_server)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(place_id: &str, name: &str, private_server: &str) -> Game {
        Game {
            place_id: place_id.into(),
            name: name.into(),
            private_server: private_server.into(),
            universe_id: String::new(),
        }
    }

    #[test]
    fn recent_games_move_to_the_top_and_are_limited() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("recent_games.json"),
            r#"[{"place_id": 1, "name": "One"}, 5]"#,
        )
        .unwrap();
        let games = RecentGames::open(folder.path());
        games.add("2", "Two", "", 5).unwrap();
        games.add("2", "Two", "code", 5).unwrap();
        games.add("1", "One", "", 5).unwrap();
        assert_eq!(
            games.list(5),
            [
                game("1", "One", ""),
                game("2", "Two", "code"),
                game("2", "Two", "")
            ]
        );
        assert_eq!(games.list(2).len(), 2);
        games.remove("2", "code").unwrap();
        assert_eq!(
            RecentGames::open(folder.path()).list(5),
            [game("1", "One", "")]
        );
    }

    #[test]
    fn favorites_keep_known_details() {
        let folder = tempfile::tempdir().unwrap();
        let favorites = Favorites::open(folder.path());
        assert!(
            !favorites.add(game("0", "", "")).unwrap()
                && !favorites.add(game("x", "", "")).unwrap()
        );
        assert!(favorites.add(game("5", "", "")).unwrap());
        assert_eq!(favorites.list()[0].name, "5");
        let details = Game {
            universe_id: "9".into(),
            ..game("5", "Five", "")
        };
        assert!(favorites.update(&details).unwrap());
        assert!(!favorites.update(&details).unwrap());
        favorites.add(game("6", "Six", "")).unwrap();
        favorites.add(game(" 5 ", "", "")).unwrap();
        assert_eq!(
            Favorites::open(folder.path()).list(),
            [details, game("6", "Six", "")]
        );
        favorites.remove("5", "").unwrap();
        assert_eq!(favorites.list(), [game("6", "Six", "")]);
    }
}
