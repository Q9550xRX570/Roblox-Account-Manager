//! The first page: chooses how the accounts are protected.

use egui::{Align2, Rect, Ui, pos2, vec2};

use crate::accounts::encryption::Method;
use crate::ui::app::{App, Core};
use crate::ui::dialogs::Message;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{FIELD_FONT, Field, Look, area, button};

const FONT: Font = Font::regular(11.0);
const OPTIONS: [(Method, &str, &str); 3] = [
    (Method::Hardware, "Hardware Encryption", "Tied to this PC. No password needed. Not portable."),
    (Method::Password, "Password Encryption", "Portable across PCs. No recovery if password is lost."),
    (Method::None, "No Encryption", "Cookies stored in plain text. Not secure."),
];

pub struct SetupPage {
    method: Method,
    /// The page with the two password fields is open.
    asks_password: bool,
    opened: bool,
    passwords: [String; 2],
    error: &'static str,
}

impl Default for SetupPage {
    fn default() -> Self {
        Self {
            method: Method::Password,
            asks_password: false,
            opened: false,
            passwords: Default::default(),
            error: "",
        }
    }
}

impl SetupPage {
    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let inside = Rect::from_min_max(rect.min + vec2(28.0, 22.0), rect.max - vec2(28.0, 20.0));
        let line = |ui: &Ui, top: f32, height: f32, words: &str, font: Font, color| {
            let place = area(inside.min.x, top, inside.width(), height);
            text::label(ui.painter(), place, Align2::LEFT_CENTER, words, font, color);
        };
        let mut y = inside.min.y;
        line(ui, y, 19.0, "Choose your encryption method", Font::bold(14.0), s.text);
        y += 19.0 + 14.0;
        let words = "Your account cookies will be stored locally. Choose how they are protected.";
        let lines = text::wrap(ui.ctx(), words, FONT, inside.width());
        text::paint_lines(ui, inside.min.x, y, &lines, FONT, s.muted);
        y += lines.len() as f32 * 15.0 + 14.0;
        ui.painter().rect_filled(area(inside.min.x, y + 1.0, inside.width(), 1.0), 0.0, s.line);
        y += 3.0 + 14.0;
        let bottom = inside.max.y - 32.0;
        let next = area(inside.max.x - 138.0, bottom, 138.0, 32.0);

        if !self.asks_password {
            for (method, name, about) in OPTIONS {
                let place = area(inside.min.x, y, inside.width(), 54.0);
                let look = Look::Choice(method == self.method);
                if button("").look(look).id(name).show(ui, place).clicked() {
                    self.method = method;
                }
                let words = Rect::from_min_max(pos2(place.min.x + 17.0, y + 11.0), place.max);
                for (row, words_in_row, x) in [(0.0, name, 0.0), (16.0, about, 10.0)] {
                    let place = area(words.min.x + x, words.min.y + row, words.width() - x, 16.0);
                    let font = Font::regular(12.0);
                    text::label(ui.painter(), place, Align2::LEFT_CENTER, words_in_row, font, s.text);
                }
                y += 54.0 + 10.0;
            }
            let folder = button("Choose Data Folder");
            let place = area(inside.min.x, bottom, folder.width(ui.painter()), 32.0);
            if folder.show(ui, place).clicked() {
                core.act(App::choose_data_folder);
            }
            if button("Continue").look(Look::Primary).font(Font::bold(11.0)).show(ui, next).clicked() {
                match self.method {
                    Method::Password => {
                        self.asks_password = true;
                        self.opened = false;
                        self.passwords = Default::default();
                        self.error = "";
                    }
                    Method::Hardware => core.act(|app| app.set_up(Method::Hardware, None)),
                    Method::None => {
                        let text = "Your account data will be stored in plain text.\n\
                            Anyone with access to your files can read your cookies.\n\n\
                            Are you sure you want to continue without encryption?";
                        core.open(Message::warn_and_ask("No Encryption", text, |app| app.set_up(Method::None, None)));
                    }
                }
            }
            return;
        }

        line(ui, y, 15.0, "IMPORTANT: There is NO password recovery.", FONT, s.note);
        line(ui, y + 15.0, 15.0, "A lost password means permanent data loss.", FONT, s.note);
        y += 30.0 + 10.0;
        let captions = ["Enter your password (min. 8 characters):", "Confirm password:"];
        let mut enter = false;
        for (index, (caption, hint)) in captions.into_iter().zip(["Password", "Confirm password"]).enumerate() {
            line(ui, y, 17.0, caption, FIELD_FONT, s.text);
            y += 27.0;
            let place = area(inside.min.x, y, inside.width(), 34.0);
            let field = Field::new(hint, &mut self.passwords[index]).placeholder(hint).secret(true);
            let response = field.focus(index == 0 && !self.opened).show(ui, place);
            enter |= response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            y += 44.0;
        }
        self.opened = true;
        line(ui, y, 15.0, self.error, FONT, s.error);
        let back = button("Back");
        let place = area(inside.min.x, bottom, back.width(ui.painter()), 32.0);
        if back.show(ui, place).clicked() {
            self.asks_password = false;
        }
        if enter | button("Confirm").look(Look::Primary).font(Font::bold(11.0)).show(ui, next).clicked() {
            let [password, again] = &self.passwords;
            if password.chars().count() < 8 {
                self.error = "Password must be at least 8 characters.";
            } else if password != again {
                self.error = "Passwords do not match.";
            } else {
                let password = password.clone();
                core.act(move |app| app.set_up(Method::Password, Some(password)));
            }
        }
    }
}
