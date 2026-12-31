//! Presets: accounts and a game that are started together.

use crate::features::presets::{MOST, Preset};
use crate::features::shortcuts;
use crate::roblox::is_place_id;
use crate::say;
use crate::ui::app::App;
use crate::ui::dialogs::Input;

/// Longer names would make the menu too wide.
const LONGEST_NAME: usize = 40;

/// What a preset starts, for the window that asks for its name.
fn describe(preset: &Preset) -> String {
    let accounts = match preset.accounts.len() {
        1 => "1 account".to_owned(),
        count => format!("{count} accounts"),
    };
    let game = match (preset.place_id.as_str(), preset.private_server.as_str()) {
        ("", "") => "Roblox Home".to_owned(),
        ("", _) => "the private server".to_owned(),
        (place, "") => format!("Place ID {place}"),
        (place, _) => format!("the private server of Place ID {place}"),
    };
    format!("{accounts} and {game}")
}

impl App {
    /// Remembers the selected accounts with the game of the Accounts page.
    pub fn ask_to_save_preset(&mut self) {
        let Some(accounts) = self.selected_accounts("Select the accounts for the preset first.") else { return };
        let page = &self.pages.accounts;
        let (place_id, private_server) = (page.place_id.trim().to_owned(), page.private_server.trim().to_owned());
        if !place_id.is_empty() && !is_place_id(&place_id) {
            return self.core.show_error("Invalid Place ID", "The Place ID can only contain digits.");
        }
        let preset = Preset { name: String::new(), accounts, place_id, private_server };
        let label = format!("Name for {}:", describe(&preset));
        let input = Input::new("Save as Preset", &label, "", move |app, name| {
            let name: String = name.trim().chars().take(LONGEST_NAME).collect();
            let preset = Preset { name: name.trim().to_owned(), ..preset };
            if preset.name.is_empty() {
                return;
            }
            match app.core.presets.find(&preset.name) {
                Some(known) => {
                    let text = format!("The preset \"{}\" exists already. Replace it?", known.name);
                    app.core.ask("Replace Preset", text, true, move |app| app.save_preset(preset));
                }
                None if app.core.presets.list().len() >= MOST => {
                    let text = format!("There can be {MOST} presets. Delete one of them first.");
                    app.core.show_error("Too Many Presets", text);
                }
                None => app.save_preset(preset),
            }
        });
        self.core.open(input);
    }

    fn save_preset(&mut self, preset: Preset) {
        let name = preset.name.clone();
        match self.core.presets.save(preset) {
            Ok(()) => say!("[INFO] Saved the preset {name}."),
            Err(error) => {
                self.core.show_error("Save as Preset", format!("The preset could not be saved:\n{error}"));
            }
        }
    }

    pub fn launch_preset(&mut self, name: &str) {
        let Some(preset) = self.core.presets.find(name) else {
            let text = format!("There is no preset \"{name}\" any more.");
            return self.core.show_error("Preset Not Found", text);
        };
        let Preset { name, accounts, place_id, private_server } = preset;
        let (left, removed): (Vec<_>, Vec<_>) =
            accounts.into_iter().partition(|account| self.core.store.get(account).is_some());
        if left.is_empty() {
            let text = format!("None of the accounts of \"{name}\" is saved in the program any more.");
            return self.core.show_error("No Accounts Left", text);
        }
        if !removed.is_empty() {
            say!("[WARNING] Preset {name}: left out {}, not saved any more.", removed.join(", "));
        }
        self.accept_invalid(left, move |app, names| {
            app.confirm_launch(&format!("the preset \"{name}\""), names, move |app, names| {
                if place_id.is_empty() && private_server.is_empty() {
                    app.start_home(names);
                } else {
                    app.join(names, place_id, private_server);
                }
            });
        });
    }

    /// Puts a shortcut on the desktop that starts a preset.
    pub fn create_preset_shortcut(&mut self, name: String) {
        let folder = self.core.data_dir.clone();
        let work = move || shortcuts::create_for_preset(&folder, &name);
        self.core.tasks.run("preset shortcut", work, |app, result| match result {
            Ok(name) => app.core.show_info("Shortcut Created", format!("\"{name}\" is on the desktop.")),
            Err(failure) => app.core.show_failure(&failure),
        });
    }

    pub fn ask_to_delete_preset(&mut self, name: String) {
        let text = format!("Delete the preset \"{name}\"? Its accounts stay.");
        self.core.ask("Delete Preset", text, false, move |app| {
            if let Err(error) = app.core.presets.remove(&name) {
                app.core.show_error("Delete Preset", format!("The preset could not be deleted:\n{error}"));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers};

    use super::*;
    use crate::ui::headless::{Stage, testing};

    /// Writes into the newest dialog and presses Enter.
    fn answer(stage: &mut Stage, text: &str) {
        stage.settle();
        let dialog = stage.dialog();
        if !text.is_empty() {
            stage.frame(dialog, &[Event::Text(text.into())]);
        }
        for pressed in [true, false] {
            let (key, modifiers) = (Key::Enter, Modifiers::NONE);
            stage.frame(dialog, &[Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        stage.settle();
    }

    #[test]
    fn a_preset_is_saved_replaced_and_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.settle();
        let ask = |stage: &mut Stage, place: &str| {
            stage.app.pages.accounts.set_game(place, " link ");
            stage.app.ask_to_save_preset();
        };
        ask(&mut stage, "10");
        assert_eq!(stage.titles(), ["Save as Preset"]);
        answer(&mut stage, " Farm ");
        let (name, private_server) = ("Farm".into(), "link".into());
        let expected = Preset { name, accounts: vec!["A".into()], place_id: "10".into(), private_server };
        assert_eq!(stage.app.core.presets.list(), [expected]);
        assert!(stage.titles().is_empty());

        ask(&mut stage, "20");
        answer(&mut stage, "farm");
        assert_eq!(stage.titles(), ["Replace Preset"]);
        assert_eq!(stage.app.core.presets.list()[0].place_id, "10");
        answer(&mut stage, "");
        assert_eq!(stage.app.core.presets.list()[0].place_id, "20");

        ask(&mut stage, "2x");
        assert_eq!(stage.titles(), ["Invalid Place ID"]);
        answer(&mut stage, "");
        // Enter alone does not delete anything.
        stage.app.ask_to_delete_preset("farm".into());
        assert_eq!(stage.titles(), ["Delete Preset"]);
        answer(&mut stage, "");
        assert_eq!(stage.app.core.presets.list().len(), 1);
    }

    #[test]
    fn only_saved_accounts_are_started() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.settle();
        for (name, accounts) in [("Gone", vec!["X".into()]), ("Home", vec!["X".into(), "B".into()])] {
            let preset = Preset { name: name.into(), accounts, ..Preset::default() };
            stage.app.core.presets.save(preset).unwrap();
        }
        stage.app.core.settings.save("confirm_before_launch", true).unwrap();
        stage.app.launch_preset("Gone");
        assert_eq!(stage.titles(), ["No Accounts Left"]);
        answer(&mut stage, "");
        stage.app.launch_preset("Home");
        assert_eq!(stage.titles(), ["Confirm Launch"]);
    }

    #[test]
    fn the_name_window_says_what_is_saved() {
        let of = |count: usize, place_id: &str, private_server: &str| {
            let accounts = vec!["A".to_owned(); count];
            let (place_id, private_server) = (place_id.into(), private_server.into());
            describe(&Preset { name: String::new(), accounts, place_id, private_server })
        };
        assert_eq!(of(1, "", ""), "1 account and Roblox Home");
        assert_eq!(of(3, "5", ""), "3 accounts and Place ID 5");
        assert_eq!(of(2, "", "link"), "2 accounts and the private server");
        assert_eq!(of(2, "5", "link"), "2 accounts and the private server of Place ID 5");
    }
}
