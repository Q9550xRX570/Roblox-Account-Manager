//! The theme the interface shows now.

use std::path::Path;
use std::sync::Arc;

use super::app::Tasks;
use super::background::Player;
use super::style::{Interface, Style, set_style};
use crate::core::{Failure, Settings};
use crate::say;
use crate::theme::{Library, Theme, ThemeError};

pub struct Appearance {
    pub library: Arc<Library>,
    theme: Theme,
    interface: Interface,
    pub background: Player,
    /// The background of the theme could not be shown.
    failed: bool,
    /// The background was chosen by the user and not by the start of the program.
    chosen: bool,
}

impl Appearance {
    pub fn new(data_dir: &Path, settings: Settings, tasks: &Tasks) -> Self {
        let interface = Interface::load(&settings);
        let library = Arc::new(Library::new(data_dir, settings));
        let (pictures, failures) = (tasks.clone(), tasks.clone());
        let background = Player::new(
            move || pictures.refresh(),
            move |path, text| failures.post(move |app| app.background_failed(&path, text)),
        );
        let theme = library.startup();
        let mut appearance = Self { library, theme, interface, background, failed: false, chosen: false };
        appearance.background.show(&appearance.theme.background);
        appearance.update_style();
        appearance
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Whether something is shown behind the interface.
    fn has_media(&self) -> bool {
        !self.failed && self.theme.background.enabled && !self.theme.background.path.is_empty()
    }

    fn update_style(&self) {
        set_style(Style::new(&self.theme.colors, self.has_media(), self.interface));
    }

    pub fn interface(&self) -> Interface {
        self.interface
    }

    pub fn set_interface(&mut self, interface: Interface) {
        self.interface = interface;
        self.update_style();
    }

    /// Shows a theme without remembering it.
    pub fn apply(&mut self, theme: &Theme) -> Result<(), ThemeError> {
        theme.validate()?;
        let is_new = theme.background != self.theme.background;
        self.theme = theme.clone();
        if is_new {
            self.failed = false;
            self.chosen = true;
            self.background.show(&theme.background);
        }
        self.update_style();
        Ok(())
    }

    /// Shows a saved theme, also after the next start.
    pub fn activate(&mut self, theme: &Theme) -> Result<(), ThemeError> {
        self.library.activate(&theme.id)?;
        self.apply(theme)
    }

    /// Returns what the user has to know about it now.
    pub fn failed(&mut self, path: &str, text: String) -> Option<Failure> {
        if !self.background.is_showing(path) {
            return None;
        }
        say!("[WARNING] {text}");
        self.background.stop();
        self.failed = true;
        self.update_style();
        self.library.add_issue(text.clone());
        self.chosen.then(|| {
            Failure::new(
                "BACKGROUND_DECODE_FAILED",
                "Background Could Not Open",
                "Choose another background file. Your theme colors are still available.",
            )
            .detail(text)
        })
    }
}
