//! Favorites: games the user has saved, with a name of their own when they want.

use crate::features::game_search;
use crate::features::games::Game;
use crate::roblox::{is_place_id, share_link};
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::{AddFavorite, GamesSelector, Input, LONGEST_NAME};

const TITLE: &str = "Favorite Games";

impl App {
    /// The list of all favorites.
    pub fn open_favorites(&mut self) {
        let selector = GamesSelector::new(&mut self.core).with_favorites();
        self.core.open(selector);
    }

    /// Asks for a name for the game of the Accounts page and saves it.
    pub fn ask_to_save_game(&mut self) {
        let page = &self.pages.accounts;
        let (place_id, private_server) = (page.place_id.trim().to_owned(), page.private_server.trim().to_owned());
        let game = Game { place_id, private_server, ..Game::default() };
        if is_place_id(&game.place_id) {
            return self.core.open(AddFavorite::new(game));
        }
        if !game.place_id.is_empty() {
            return self.core.show_error("Invalid Place ID", "The Place ID can only contain digits.");
        }
        // A link alone names its game.
        let first = self.pages.accounts.selection(&self.core).into_iter().next();
        let cookie = first.and_then(|name| self.core.store.get(&name)).map(|account| account.cookie);
        let link = game.private_server.clone();
        self.core.tasks.run(
            "resolve server",
            move || share_link::resolve(&link, cookie.as_deref()),
            move |app, target| match target {
                Some(target) => app.core.open(AddFavorite::new(Game { place_id: target.place_id, ..game })),
                None => app
                    .core
                    .show_error("Invalid Private Server", "Could not resolve a Place ID from the Private Server Link."),
            },
        );
    }

    /// Saves a favorite and looks up what is not known about it.
    pub fn save_favorite(&mut self, game: Game) {
        if let Err(error) = self.core.favorites.add(game.clone()) {
            return self.core.show_error(TITLE, format!("The favorite game could not be saved:\n{error}"));
        }
        say!("[SUCCESS] Added favorite: {} (Place {})", game.title(), game.place_id);
        // The open window looks up all of them.
        if GamesSelector::reload(&mut self.core) || !game.name.is_empty() {
            return;
        }
        let favorites = self.core.favorites.clone();
        let look_up = move || match game_search::complete(&[game]).first() {
            Some(game) => favorites.update(game).map(|_| ()),
            None => Ok(()),
        };
        self.core.tasks.run("favorite game", look_up, |_, saved| {
            if let Err(error) = saved {
                say!("[WARNING] Favorite games could not be saved: {error}");
            }
        });
    }

    pub fn ask_to_rename_favorite(&mut self, game: Game) {
        let label = "Name of the game, empty for the one on Roblox:";
        let shown = game.title().to_owned();
        self.core.open(Input::new("Rename Game", label, &shown.clone(), move |app, name| {
            // The name on Roblox can be longer than one of the user.
            if name.trim() == shown {
                return;
            }
            let name: String = name.trim().chars().take(LONGEST_NAME).collect();
            if let Err(error) = app.core.favorites.rename(&game.place_id, &game.private_server, &name) {
                let text = format!("The favorite game could not be saved:\n{error}");
                return app.core.show_error(TITLE, text);
            }
            GamesSelector::reload(&mut app.core);
        }));
    }

    pub fn remove_favorite(&mut self, game: &Game) {
        if let Err(error) = self.core.favorites.remove(&game.place_id, &game.private_server) {
            let text = format!("The favorite game could not be removed:\n{error}");
            self.core.show_error(TITLE, text);
        }
        GamesSelector::reload(&mut self.core);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers};

    use super::*;
    use crate::ui::headless::{Stage, testing};
    use crate::ui::style::Interface;

    /// Writes into the field with the keyboard of the newest dialog and presses Enter.
    fn answer(stage: &mut Stage, text: &str) {
        stage.settle();
        let dialog = stage.dialog();
        stage.frame(dialog, &[Event::Text(text.into())]);
        for pressed in [true, false] {
            let (key, modifiers) = (Key::Enter, Modifiers::NONE);
            stage.frame(dialog, &[Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        stage.settle();
    }

    #[test]
    fn the_game_of_the_page_is_saved_with_a_name() {
        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = testing::stage(folder.path());
            stage.app.set_interface(interface);
            stage.settle();
            stage.app.pages.accounts.set_game(" 10 ", " link ");
            stage.app.ask_to_save_game();
            assert_eq!(stage.titles(), ["Add Favorite Game"]);
            answer(&mut stage, " My farm ");
            assert!(stage.titles().is_empty());
            let saved = stage.app.core.favorites.find("10", "link").unwrap();
            assert_eq!(saved.title(), "My farm");

            stage.app.ask_to_rename_favorite(saved.clone());
            answer(&mut stage, "Trade");
            assert_eq!(stage.app.core.favorites.list()[0].title(), "Trade");
            stage.app.remove_favorite(&saved);
            assert!(stage.app.core.favorites.list().is_empty());
        }
    }

    #[test]
    fn a_wrong_place_is_not_saved() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.settle();
        stage.app.pages.accounts.set_game("1x", "");
        stage.app.ask_to_save_game();
        assert_eq!(stage.titles(), ["Invalid Place ID"]);
    }

    #[test]
    fn a_long_name_of_roblox_is_not_shortened_by_looking_at_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        let game = Game { place_id: "1".into(), name: "N".repeat(50), ..Game::default() };
        stage.app.core.favorites.add(game.clone()).unwrap();
        stage.app.ask_to_rename_favorite(game.clone());
        answer(&mut stage, &game.name);
        assert_eq!(stage.app.core.favorites.list(), [game]);
    }
}
