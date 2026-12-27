//! Asks for the password before the accounts can be opened.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Align2, Key, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::fonts::Font;
use super::style::style;
use super::text;
use super::widgets::{Field, Look, area, button};
use super::window::{Placement, WindowKey, WindowSpec};
use crate::accounts::AccountStore;
use crate::accounts::store::StartupError;
use crate::core::paths::Locations;
use crate::features::profile;
use crate::platform;
use crate::platform::files::{self, FileRequest};

const FONT: Font = Font::regular(11.0);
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

impl Unlock {
    pub fn new(data_dir: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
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
            ..WindowSpec::dialog(0, "", size, owner)
        };
        let height = if self.error.is_empty() { 169.0 } else { 209.0 };
        let mut windows = vec![window(PASSWORD, "Password Required", vec2(420.0, height), WindowKey::Main)];
        windows.extend(self.question.map(|question| match question {
            Question::Help => {
                let lines = text::wrap(ctx, HELP[1], FONT, 247.0).len();
                window(QUESTION, "Forgot your password?", vec2(290.0, 104.0 + lines as f32 * 15.0), PASSWORD)
            }
            Question::Wipe => {
                let size = vec2(self.wipe_width(ctx) + 73.0, 120.0);
                window(QUESTION, "Permanently Wipe RAM Data?", size, PASSWORD)
            }
        }));
        windows
    }

    fn wipe_text(&self) -> [String; 2] {
        let text = "Permanently delete RAM's saved accounts, settings, and files in this folder?";
        [text.into(), self.data_dir.display().to_string()]
    }

    fn wipe_width(&self, ctx: &egui::Context) -> f32 {
        self.wipe_text().iter().map(|line| text::text_width(ctx, line, FONT)).fold(200.0, f32::max).ceil()
    }

    pub fn show(&mut self, key: WindowKey, ui: &mut Ui) {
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

        let words = "Forgot your password?";
        let place = area(20.0, link, text::text_width(ui.ctx(), words, FONT).ceil(), 26.0);
        let response = ui.interact(place, ui.scope_id().with("forgot"), egui::Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        text::label(ui.painter(), place, Align2::LEFT_CENTER, words, FONT, s.muted);
        ui.painter().rect_filled(area(place.min.x, place.center().y + 7.0, place.width(), 1.0), 0.0, s.muted);
        if response.has_focus() {
            ui.painter().rect_stroke(place, 0.0, Stroke::new(1.0, s.muted), StrokeKind::Inside);
        }
        if response.clicked() {
            self.question = Some(Question::Help);
        }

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
                super::dialogs::paint_warning(ui.painter(), pos2(11.0, 11.0));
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
            match profile::wipe(&self.data_dir) {
                Ok(()) => self.result = Some(Unlocked::Restart(false)),
                Err(error) => platform::native_error("Could Not Wipe Data", &error.to_string()),
            }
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
