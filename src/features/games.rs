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
    /// What the user calls a favorite, or nothing. `name` stays the one on Roblox.
    pub custom_name: String,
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
            custom_name: field(object, "custom_name").trim().to_owned(),
        };
        (!game.place_id.is_empty()).then_some(game)
    }

    fn is(&self, place_id: &str, private_server: &str) -> bool {
        self.place_id == place_id && self.private_server == private_server
    }

    /// How the game is shown: the name of the user, the one on Roblox, or the Place ID when nothing else is known.
    pub fn title(&self) -> &str {
        [&self.custom_name, &self.name].into_iter().find(|name| !name.is_empty()).unwrap_or(&self.place_id)
    }

    /// The same for lists that have no other sign for a private server.
    pub fn label(&self) -> String {
        if self.private_server.is_empty() { self.title().to_owned() } else { format!("[P] {}", self.title()) }
    }
}

fn read_list(value: Value) -> Option<Vec<Game>> {
    Some(value.as_array()?.iter().filter_map(Game::read).collect())
}

/// `recent_games.json`, newest first
pub struct RecentGames(Stored<Vec<Game>>);

impl RecentGames {
    pub fn open(data_dir: &Path) -> Self {
        Self(Stored::open(data_dir.join("recent_games.json"), ".recent_games.", read_list, |games| {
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
        }))
    }

    /// Entries over the limit are forgotten.
    pub fn version(&self) -> u64 {
        self.0.version()
    }

    pub fn list(&self, limit: usize) -> Vec<Game> {
        if let Err(error) = self.0.change(|games| games.truncate(limit)) {
            say!("[WARNING] Recent games history could not be trimmed: {error}");
        }
        self.0.with(|games| games.iter().take(limit).cloned().collect())
    }

    pub fn add(&self, place_id: &str, name: &str, private_server: &str, limit: usize) -> io::Result<()> {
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
                    ..Game::default()
                },
            );
            games.truncate(limit);
        })
    }

    pub fn remove(&self, place_id: &str, private_server: &str) -> io::Result<()> {
        self.0.change(|games| games.retain(|game| !game.is(place_id, private_server)))
    }
}

/// `favorites.json`, newest first
pub struct Favorites(Stored<Vec<Game>>);

impl Favorites {
    pub fn open(data_dir: &Path) -> Self {
        Self(Stored::open(data_dir.join("favorites.json"), ".favorites.", read_list, |games| {
            games
                .iter()
                .map(|game| {
                    json!({
                        "place_id": game.place_id,
                        "name": game.name,
                        "private_server": game.private_server,
                        "universe_id": game.universe_id,
                        "custom_name": game.custom_name,
                    })
                })
                .collect()
        }))
    }

    /// Another number means that the list has changed.
    pub fn version(&self) -> u64 {
        self.0.version()
    }

    pub fn list(&self) -> Vec<Game> {
        self.0.get()
    }

    /// The favorite that fits to the inputs of the user. A link alone is enough, it names its game.
    pub fn find(&self, place_id: &str, private_server: &str) -> Option<Game> {
        let (place_id, private_server) = (place_id.trim(), private_server.trim());
        let only_link = place_id.is_empty() && !private_server.is_empty();
        let fits =
            |game: &&Game| game.is(place_id, private_server) || only_link && game.private_server == private_server;
        self.0.with(|games| games.iter().find(fits).cloned())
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
            let known = games.iter().position(|old| old.is(&game.place_id, &game.private_server));
            let old = known.map(|index| games.remove(index)).unwrap_or_default();
            let or = |new: String, old: String| if new.is_empty() { old } else { new };
            let name = or(or(game.name, old.name), game.place_id.clone());
            let universe_id = or(game.universe_id, old.universe_id);
            let custom_name = or(game.custom_name.trim().to_owned(), old.custom_name);
            games.insert(0, Game { name, universe_id, custom_name, ..game });
        })?;
        Ok(true)
    }

    /// Fills in what was looked up later. Returns whether something changed.
    pub fn update(&self, game: &Game) -> io::Result<bool> {
        self.0.change(|games| {
            let before = games.clone();
            for known in games.iter_mut().filter(|known| known.is(&game.place_id, &game.private_server)) {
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

    /// Gives a favorite a name of the user. Without one, or with the same as on Roblox, it has the one on Roblox again.
    pub fn rename(&self, place_id: &str, private_server: &str, name: &str) -> io::Result<()> {
        let name = name.trim();
        self.0.change(|games| {
            for game in games.iter_mut().filter(|game| game.is(place_id, private_server)) {
                game.custom_name = if name == game.name { String::new() } else { name.to_owned() };
            }
        })
    }

    pub fn remove(&self, place_id: &str, private_server: &str) -> io::Result<()> {
        self.0.change(|games| games.retain(|game| !game.is(place_id, private_server)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(place_id: &str, name: &str, private_server: &str) -> Game {
        Game { place_id: place_id.into(), name: name.into(), private_server: private_server.into(), ..Game::default() }
    }

    #[test]
    fn recent_games_move_to_the_top_and_are_limited() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("recent_games.json"), r#"[{"place_id": 1, "name": "One"}, 5]"#).unwrap();
        let games = RecentGames::open(folder.path());
        games.add("2", "Two", "", 5).unwrap();
        games.add("2", "Two", "code", 5).unwrap();
        games.add("1", "One", "", 5).unwrap();
        assert_eq!(games.list(5), [game("1", "One", ""), game("2", "Two", "code"), game("2", "Two", "")]);
        assert_eq!(games.list(2).len(), 2);
        games.remove("2", "code").unwrap();
        assert_eq!(RecentGames::open(folder.path()).list(5), [game("1", "One", "")]);
    }

    #[test]
    fn favorites_keep_known_details() {
        let folder = tempfile::tempdir().unwrap();
        let favorites = Favorites::open(folder.path());
        assert!(!favorites.add(game("0", "", "")).unwrap() && !favorites.add(game("x", "", "")).unwrap());
        assert!(favorites.add(game("5", "", "")).unwrap());
        assert_eq!(favorites.list()[0].name, "5");
        let details = Game { universe_id: "9".into(), ..game("5", "Five", "") };
        assert!(favorites.update(&details).unwrap());
        assert!(!favorites.update(&details).unwrap());
        favorites.add(game("6", "Six", "")).unwrap();
        favorites.add(game(" 5 ", "", "")).unwrap();
        assert_eq!(Favorites::open(folder.path()).list(), [details, game("6", "Six", "")]);
        favorites.remove("5", "").unwrap();
        assert_eq!(favorites.list(), [game("6", "Six", "")]);
    }

    #[test]
    fn a_favorite_keeps_the_name_of_the_user() {
        let folder = tempfile::tempdir().unwrap();
        // Written before there were own names.
        let old = r#"[{"place_id": "5", "name": "Five", "private_server": "", "universe_id": "9"}]"#;
        std::fs::write(folder.path().join("favorites.json"), old).unwrap();
        let favorites = Favorites::open(folder.path());
        let title = |favorites: &Favorites| favorites.find("5", "").unwrap().title().to_owned();
        assert_eq!(title(&favorites), "Five");
        favorites.rename("5", "", "  My farm ").unwrap();
        // The name on Roblox changes often, and adding the game again does not forget the own one.
        favorites.update(&game("5", "Five [UPDATE]", "")).unwrap();
        favorites.add(game("5", "", "")).unwrap();
        let favorites = Favorites::open(folder.path());
        assert_eq!(title(&favorites), "My farm");
        assert_eq!(favorites.list()[0].name, "Five [UPDATE]");
        for original in ["", "Five [UPDATE]"] {
            favorites.rename("5", "", "Other").unwrap();
            favorites.rename("5", "", original).unwrap();
            assert_eq!(favorites.list()[0].custom_name, "");
            assert_eq!(title(&favorites), "Five [UPDATE]");
        }
    }

    #[test]
    fn a_favorite_is_found_by_the_inputs() {
        let folder = tempfile::tempdir().unwrap();
        let favorites = Favorites::open(folder.path());
        favorites.add(game("5", "Five", "link")).unwrap();
        assert_eq!(favorites.find(" 5 ", " link "), Some(game("5", "Five", "link")));
        assert_eq!(favorites.find("", "link"), Some(game("5", "Five", "link")));
        for (place_id, private_server) in [("5", ""), ("6", "link"), ("", "")] {
            assert_eq!(favorites.find(place_id, private_server), None);
        }
        assert_eq!(favorites.list()[0].label(), "[P] Five");
    }
}
