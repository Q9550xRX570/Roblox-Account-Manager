//! Asks for the password before the accounts can be opened.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Align2, Key, Pos2, Rect, Response, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::dialogs::{ButtonRow, modern, paint_warning};
use super::fonts::Font;
use super::icons::Icon;
use super::pages::form::font;
use super::style::{Interface, Style, set_style, style};
use super::text;
use super::widgets::{Field, Look, area, button};
use super::window::{Placement, WindowKey, WindowSpec};
use crate::core::language::{self, Language};
use crate::accounts::AccountStore;
use crate::accounts::store::StartupError;
use crate::core::Settings;
use crate::core::paths::Locations;
use crate::features::profile;
use crate::platform;
use crate::platform::files::{self, FileRequest};
use crate::theme::Library;

const FONT: Font = Font::regular(11.0);
/// Width of the contents in the modern interface.
const WIDTH: f32 = 380.0;
const FORGOT: &str = "Forgot your password?";
const ENTER: &str = "Enter your password to unlock your accounts.";
const WIPE: &str = "Permanently Wipe RAM Data?";
pub const PASSWORD: WindowKey = WindowKey::Dialog(1);
const QUESTION: WindowKey = WindowKey::Dialog(2);
const HELP: [&str; 2] = [
    "Unfortunately, there is no password recovery.",
    "Choose another data folder to keep this profile intact, or wipe this profile to start over. \
     Wiping permanently deletes its saved accounts and settings.",
];

/// How the window ended.
pub enum Unlocked {
    Open(Box<AccountStore>),
    /// Another problem than a wrong password.
    Failed(StartupError),
    Cancelled,
    /// The program has to start again. Tells whether to use the folder from the settings.
    Restart(bool),
}

pub struct Unlock {
    data_dir: PathBuf,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    password: String,
    error: String,
    opened: bool,
    /// The window about the forgotten password is open, or the one that asks before the wipe.
    question: Option<Question>,
    folder: (Sender<Option<PathBuf>>, Receiver<Option<PathBuf>>),
    pub result: Option<Unlocked>,
}

#[derive(Clone, Copy, PartialEq)]
enum Question {
    Help,
    Wipe,
}

/// Room for the symbol in front of the question before the wipe.
const SYMBOL: f32 = 54.0;

fn wipe_text(data_dir: &Path) -> [String; 2] {
    let text = "Permanently delete RAM's saved accounts, settings, and files in this folder?";
    [text.into(), data_dir.display().to_string()]
}

impl Question {
    /// The name of its window and what it says.
    fn words(self, data_dir: &Path) -> (&'static str, [String; 2]) {
        match self {
            Self::Help => (FORGOT, HELP.map(str::to_owned)),
            Self::Wipe => (WIPE, wipe_text(data_dir)),
        }
    }

    /// Height of the contents in the modern interface.
    fn height(self, ctx: &egui::Context, data_dir: &Path) -> f32 {
        let width = if self == Self::Wipe { WIDTH - SYMBOL } else { WIDTH };
        let lines = self.words(data_dir).1.map(|words| text::wrap(ctx, &words, font(), width).len());
        lines.iter().sum::<usize>() as f32 * font().line_height() + 8.0
    }
}

impl Unlock {
    pub fn new(data_dir: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let settings = Settings::new(&data_dir);
        let interface = Interface::load(&settings);
        language::set(Language::load(&settings));
        // The classic window has its own colors, like the original.
        if interface == Interface::Modern {
            let colors = Library::new(&data_dir, settings).first_colors();
            set_style(Style::new(&colors, false, interface));
        }
        Self {
            data_dir,
            wake: std::sync::Arc::new(wake),
            password: String::new(),
            error: String::new(),
            opened: false,
            question: None,
            folder: channel(),
            result: None,
        }
    }

    pub fn windows(&self, ctx: &egui::Context) -> Vec<WindowSpec> {
        let window = |key, title: &str, size, owner| WindowSpec {
            key,
            title: title.into(),
            size,
            taskbar: owner == WindowKey::Main,
            owner: Some(owner).filter(|owner| *owner != WindowKey::Main),
            placement: if owner == WindowKey::Main { Placement::ScreenCenter } else { Placement::Over(owner) },
            framed: !style().modern,
            rounded: style().modern,
            ..WindowSpec::dialog(0, "", size, owner)
        };
        if style().modern {
            let error = if self.error.is_empty() { 0.0 } else { 24.0 };
            let size = modern::size(WIDTH, modern::about_height(ctx, ENTER, WIDTH) + 36.0 + error);
            let mut windows = vec![window(PASSWORD, "Password Required", size, WindowKey::Main)];
            windows.extend(self.question.map(|question| {
                let (title, _) = question.words(&self.data_dir);
                window(QUESTION, title, modern::size(WIDTH, question.height(ctx, &self.data_dir)), PASSWORD)
            }));
            return windows;
        }
        let height = if self.error.is_empty() { 169.0 } else { 209.0 };
        let mut windows = vec![window(PASSWORD, "Password Required", vec2(420.0, height), WindowKey::Main)];
        windows.extend(self.question.map(|question| match question {
            Question::Help => {
                let lines = text::wrap(ctx, HELP[1], FONT, 247.0).len();
                window(QUESTION, FORGOT, vec2(290.0, 104.0 + lines as f32 * 15.0), PASSWORD)
            }
            Question::Wipe => {
                let size = vec2(self.wipe_width(ctx) + 73.0, 120.0);
                window(QUESTION, WIPE, size, PASSWORD)
            }
        }));
        windows
    }

    fn wipe_text(&self) -> [String; 2] {
        wipe_text(&self.data_dir)
    }

    fn wipe_width(&self, ctx: &egui::Context) -> f32 {
        self.wipe_text().iter().map(|line| text::text_width(ctx, line, FONT)).fold(200.0, f32::max).ceil()
    }

    pub fn show(&mut self, key: WindowKey, ui: &mut Ui) {
        if style().modern {
            return self.show_modern(key, ui);
        }
        ui.painter().rect_filled(ui.max_rect(), 0.0, style().solid_bg);
        match self.question {
            Some(question) if key == QUESTION => self.show_question(question, ui),
            _ if key == PASSWORD => self.show_password(ui),
            _ => {}
        }
    }

    pub fn close(&mut self, key: WindowKey) {
        if key == QUESTION { self.question = None } else { self.result = Some(Unlocked::Cancelled) }
    }

    fn show_password(&mut self, ui: &mut Ui) {
        let s = style();
        // The rows move apart a little when there is an error, like in the original.
        let (first, field, link) = if self.error.is_empty() { (15.0, 41.0, 85.0) } else { (23.0, 49.0, 125.0) };
        let caption = area(20.0, 16.0, 380.0, first);
        text::label(ui.painter(), caption, Align2::LEFT_CENTER, "Enter your password to unlock:", FONT, s.text);
        let input = Field::new("password", &mut self.password).placeholder("Password").secret(true);
        let response = input.focus(!self.opened).show(ui, area(20.0, field, 380.0, 34.0));
        self.opened = true;
        if response.changed() {
            self.error.clear();
        }
        if !self.error.is_empty() {
            let place = area(20.0, 93.0, 380.0, 22.0);
            text::label(ui.painter(), place, Align2::LEFT_CENTER, &self.error, FONT, s.error);
        }

        let response = self.forgot_link(ui, pos2(20.0, link));

        let top = link + 36.0;
        let cancel = button("Cancel").padding(12.0).show(ui, area(341.0, top, 59.0, 32.0));
        let unlock = button("Unlock").padding(12.0).show(ui, area(270.0, top, 61.0, 32.0));
        let (enter, escape) = ui.input(|input| (input.key_pressed(Key::Enter), input.key_pressed(Key::Escape)));
        if cancel.clicked() || escape {
            self.result = Some(Unlocked::Cancelled);
        } else if unlock.clicked() || (enter && !cancel.has_focus() && !response.has_focus()) {
            self.unlock();
        }
    }

    /// Opens the window about the forgotten password.
    fn forgot_link(&mut self, ui: &mut Ui, corner: Pos2) -> Response {
        let s = style();
        let place = area(corner.x, corner.y, text::text_width(ui.ctx(), FORGOT, FONT).ceil(), 26.0);
        let response = ui.interact(place, ui.scope_id().with("forgot"), egui::Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        text::label(ui.painter(), place, Align2::LEFT_CENTER, FORGOT, FONT, s.muted);
        ui.painter().rect_filled(area(place.min.x, place.center().y + 7.0, place.width(), 1.0), 0.0, s.muted);
        if response.has_focus() {
            ui.painter().rect_stroke(place, 0.0, Stroke::new(1.0, s.muted), StrokeKind::Inside);
        }
        if response.clicked() {
            self.question = Some(Question::Help);
        }
        response
    }

    /// The windows of the modern interface.
    fn show_modern(&mut self, key: WindowKey, ui: &mut Ui) {
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        let closed = match self.question {
            Some(question) if key == QUESTION => {
                let (title, lines) = question.words(&self.data_dir);
                modern::frame(ui, title) | self.show_modern_question(question, &lines, ui)
            }
            _ if key == PASSWORD => modern::frame(ui, "Password Required") | self.show_modern_password(ui),
            _ => return,
        };
        if closed || escape {
            self.close(key);
        }
    }

    /// Returns whether the user does not want to enter it.
    fn show_modern_password(&mut self, ui: &mut Ui) -> bool {
        let body = modern::about(ui, modern::body(ui), ENTER);
        let input = Field::new("password", &mut self.password).placeholder("Password").secret(true).pill(Icon::Lock);
        let input = input.font(font()).focus(!self.opened);
        let response = input.show(ui, area(body.min.x, body.min.y, body.width(), 36.0));
        self.opened = true;
        if response.changed() {
            self.error.clear();
        }
        if !self.error.is_empty() {
            let place = area(body.min.x, body.min.y + 44.0, body.width(), 16.0);
            text::label(ui.painter(), place, Align2::LEFT_CENTER, &self.error, FONT, style().error);
        }
        let foot = modern::foot(ui);
        let link = self.forgot_link(ui, pos2(foot.min.x, foot.min.y + 4.0));
        let enter = if link.has_focus() { None } else { Some(0) };
        match ButtonRow::wide(&["Unlock", "Cancel"]).default(enter).show(ui, 0.0, 0.0) {
            Some(0) => self.unlock(),
            Some(_) => return true,
            None => {}
        }
        false
    }

    /// Returns whether the window is closed.
    fn show_modern_question(&mut self, question: Question, lines: &[String], ui: &mut Ui) -> bool {
        let s = style();
        let body = modern::body(ui);
        let mut corner = body.min;
        if question == Question::Wipe {
            paint_warning(ui.painter(), corner);
            corner.x += SYMBOL;
        }
        for (index, words) in lines.iter().enumerate() {
            let lines = text::wrap(ui.ctx(), words, font(), body.max.x - corner.x);
            // First what matters, then the details.
            text::paint_lines(ui, corner.x, corner.y, &lines, font(), if index == 0 { s.text } else { s.muted });
            corner.y += lines.len() as f32 * font().line_height() + 8.0;
        }
        let labels: &[&str] = match question {
            Question::Help => &["Choose Data Folder", "Cancel", "Wipe Data"],
            Question::Wipe => &["Wipe Data", "Cancel"],
        };
        let mut row = ButtonRow::wide(labels).default(None);
        match question {
            Question::Help => (row.danger, row.aside) = (Some(2), 1),
            Question::Wipe => (row.main, row.danger) = (None, Some(0)),
        }
        match (question, row.show(ui, 0.0, 0.0)) {
            (Question::Help, Some(0)) => self.choose_folder(),
            (Question::Help, Some(2)) => {
                self.question = Some(Question::Wipe);
                return false;
            }
            (Question::Wipe, Some(0)) => self.wipe(),
            (_, None) => return false,
            _ => {}
        }
        true
    }

    /// Deletes everything and starts again.
    fn wipe(&mut self) {
        match profile::wipe(&self.data_dir) {
            Ok(()) => self.result = Some(Unlocked::Restart(false)),
            Err(error) => platform::native_error("Could Not Wipe Data", &error.to_string()),
        }
    }

    fn unlock(&mut self) {
        let password = std::mem::take(&mut self.password);
        self.opened = false;
        if password.is_empty() {
            self.error = "Enter your password to unlock RAM.".into();
            return;
        }
        match AccountStore::open(&self.data_dir, Some(&password)) {
            Ok(store) => self.result = Some(Unlocked::Open(Box::new(store))),
            Err(StartupError::WrongPassword(_)) => self.error = "Incorrect password. Please try again.".into(),
            Err(error) => self.result = Some(Unlocked::Failed(error)),
        }
    }

    fn show_question(&mut self, question: Question, ui: &mut Ui) {
        let s = style();
        let window = ui.max_rect();
        let mut right = window.max.x - 11.0;
        let top = window.max.y - 43.0;
        let mut place = |ui: &Ui, label: &str, padding: f32| -> Rect {
            let width = button(label).padding(padding).width(ui.painter()).ceil();
            right -= width + 6.0;
            Rect::from_min_size(pos2(right + 6.0, top), vec2(width, 32.0))
        };
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        let cancel = place(ui, "Cancel", 12.0);
        let mut close = button("Cancel").padding(12.0).show(ui, cancel).clicked() || escape;
        let mut wipe = false;
        match question {
            Question::Help => {
                let lines = text::wrap(ui.ctx(), HELP[1], FONT, 247.0);
                let first = area(32.0, 11.0, 247.0, 15.0);
                text::label(ui.painter(), first, Align2::LEFT_CENTER, HELP[0], FONT, s.text);
                text::paint_lines(ui, 32.0, 39.0, &lines, FONT, s.text);
                let folder = place(ui, "Choose Data Folder", 12.0);
                if button("Choose Data Folder").padding(12.0).show(ui, folder).clicked() {
                    self.choose_folder();
                    close = true;
                }
                let rect = place(ui, "Wipe Data", 12.0);
                if button("Wipe Data").padding(12.0).look(Look::Wipe).show(ui, rect).clicked() {
                    self.question = Some(Question::Wipe);
                }
            }
            Question::Wipe => {
                paint_warning(ui.painter(), pos2(11.0, 11.0));
                let [text, folder] = self.wipe_text();
                for (top, line) in [(11.0, text), (41.0, folder)] {
                    let place = Rect::from_min_size(pos2(62.0, top), Vec2::new(window.width() - 73.0, 15.0));
                    text::label(ui.painter(), place, Align2::LEFT_CENTER, &line, FONT, s.text);
                }
                let rect = place(ui, "Wipe Data", 12.0);
                wipe = button("Wipe Data").padding(12.0).look(Look::Wipe).show(ui, rect).clicked();
            }
        }
        if wipe {
            self.wipe();
            close = true;
        }
        if close {
            self.question = None;
        }
    }

    fn choose_folder(&self) {
        let (sender, wake, owner) = (self.folder.0.clone(), self.wake.clone(), files::owner());
        let request = FileRequest::folder("Choose Data Folder").start_in(&self.data_dir);
        std::thread::spawn(move || {
            let _ = sender.send(files::choose(&request, owner));
            wake();
        });
    }

    /// Uses the folder the user has chosen.
    pub fn tick(&mut self) {
        while let Ok(Some(folder)) = self.folder.1.try_recv() {
            let result = if folder == self.data_dir {
                Err("Choose a different data folder.".to_owned())
            } else {
                Locations::from_system().set_preferred_data_dir(Some(&folder))
            };
            match result {
                Ok(()) => self.result = Some(Unlocked::Restart(true)),
                Err(error) => platform::native_error("Could Not Set Data Folder", &error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use egui::{Event, Modifiers};

    use super::*;
    use crate::accounts::encryption::Method;
    use crate::accounts::store::testing::store;
    use crate::theme::Theme;
    use crate::ui::headless::Headless;

    /// Draws the windows. The events go to the newest one.
    fn draw(unlock: &mut Unlock, windows: &mut HashMap<WindowKey, Headless>, events: &[Event]) {
        let (ctx, _) = crate::ui::new_context();
        for event in events.iter().map(Some).chain([None; 2]) {
            let specs = unlock.windows(&ctx);
            let newest = specs.last().unwrap().key;
            for spec in specs {
                assert_eq!(spec.framed, !style().modern);
                assert_eq!(spec.rounded, style().modern);
                let window = windows.entry(spec.key).or_insert_with(|| Headless::new(spec.size, 1.0));
                window.resize(spec.size);
                let events = if spec.key == newest { event.cloned().into_iter().collect() } else { Vec::new() };
                window.run(events, |ui| unlock.show(spec.key, ui));
            }
        }
    }

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn the_password_opens_the_accounts_in_both_interfaces() {
        let folder = tempfile::tempdir().unwrap();
        store(folder.path()).switch_encryption(Method::Password, Some("12345678")).unwrap();
        let settings = Settings::new(folder.path());
        for interface in Interface::ALL {
            settings.save(Interface::SETTING, interface.name()).unwrap();
            settings.save("active_theme", "builtin:nord").unwrap();
            let mut unlock = Unlock::new(folder.path().to_owned(), || {});
            assert_eq!(style().modern, interface == Interface::Modern);
            // The classic window has its own colors.
            let theme = if style().modern { "nord" } else { "default" };
            assert_eq!(style().palette, Theme::builtin(theme).unwrap().colors);

            let mut windows = HashMap::new();
            draw(&mut unlock, &mut windows, &[]);
            draw(&mut unlock, &mut windows, &[Event::Text("wrong".into()), key(Key::Enter)]);
            assert_eq!(unlock.error, "Incorrect password. Please try again.");
            assert!(unlock.password.is_empty() && unlock.result.is_none());
            draw(&mut unlock, &mut windows, &[Event::Text("12345678".into())]);
            assert!(unlock.error.is_empty());

            // Escape closes only the newest window.
            for question in [Question::Help, Question::Wipe] {
                unlock.question = Some(question);
                draw(&mut unlock, &mut windows, &[]);
                draw(&mut unlock, &mut windows, &[key(Key::Escape)]);
                assert!(unlock.question.is_none() && unlock.result.is_none());
            }
            draw(&mut unlock, &mut windows, &[key(Key::Enter)]);
            assert!(matches!(unlock.result, Some(Unlocked::Open(_))));
        }
    }
}
