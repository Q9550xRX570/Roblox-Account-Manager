//! Dialogs for adding accounts and for their notes.

use std::fs;
use std::path::Path;

use egui::{Align2, Ui, Vec2, vec2};

use super::{ButtonRow, Dialog, Message, modern, side_button};
use crate::platform::files::FileRequest;
use crate::say;
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::pages::form::font;
use crate::ui::pages::modern::with_scroll_bar;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Field, SCROLL_BAR, Scroll, TextArea, area, clipped};

const LABEL: Font = Font::regular(11.0);
const CODE: Font = Font::mono(11.0);

// Explanations in the modern interface.
const COOKIES: &str = "Paste one or more .ROBLOSECURITY cookies. The accounts they belong to are added.";
const JAVASCRIPT: &str =
    "A browser opens for the login. You can paste Javascript here that runs when the page has loaded.";
const NOTE: &str = "The note is shown next to the name of the account.";
const PASSWORDS: &str = "One account in each row, or a .txt file with lines like Username:Password.";

fn label(ui: &Ui, rect: egui::Rect, text: &str) {
    text::label(ui.painter(), rect, Align2::LEFT_CENTER, text, LABEL, style().text);
}

#[derive(Default)]
pub struct ImportCookies {
    text: String,
    opened: bool,
}

impl Dialog for ImportCookies {
    fn title(&self) -> String {
        "Import Cookie".into()
    }

    fn size(&self, ctx: &egui::Context) -> Vec2 {
        if style().modern {
            return modern::size(440.0, modern::about_height(ctx, COOKIES, 440.0) + 96.0);
        }
        vec2(480.0, 200.0)
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let place = if style().modern {
            modern::about(ui, modern::body(ui), COOKIES)
        } else {
            label(ui, area(16.0, 16.0, 448.0, 18.0), "Import Account from Cookie");
            label(ui, area(16.0, 44.0, 448.0, 18.0), "Paste one or more .ROBLOSECURITY cookie(s) below:");
            area(16.0, 72.0, 448.0, 70.0)
        };
        TextArea::new("cookies", &mut self.text)
            .placeholder("_|WARNING:-Cookie1 _|WARNING:-Cookie2")
            .font(CODE)
            .focus(!self.opened)
            .show(ui, place);
        self.opened = true;
        match ButtonRow::wide(&["Import", "Cancel"]).show(ui, 464.0, 152.0) {
            Some(0) => {
                let text = self.text.trim().to_owned();
                if text.is_empty() {
                    return true;
                }
                core.act(move |app| app.import_cookies(text));
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

#[derive(Default)]
pub struct Javascript {
    text: String,
    opened: bool,
}

impl Dialog for Javascript {
    fn title(&self) -> String {
        "Add via Javascript".into()
    }

    fn size(&self, ctx: &egui::Context) -> Vec2 {
        if style().modern {
            return modern::size(440.0, modern::about_height(ctx, JAVASCRIPT, 440.0) + 146.0);
        }
        vec2(480.0, 260.0)
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let place = if style().modern {
            modern::about(ui, modern::body(ui), JAVASCRIPT)
        } else {
            label(ui, area(16.0, 16.0, 448.0, 15.0), "A browser will open for login.");
            let hint = "Optionally paste Javascript to execute after the page loads:";
            label(ui, area(16.0, 31.0, 448.0, 15.0), hint);
            area(16.0, 56.0, 448.0, 146.0)
        };
        TextArea::new("javascript", &mut self.text)
            .placeholder("// optional JS\nconsole.log('hello');")
            .font(CODE)
            .focus(!self.opened)
            .show(ui, place);
        self.opened = true;
        match ButtonRow::wide(&["Open Browser", "Cancel"]).show(ui, 464.0, 212.0) {
            Some(0) => {
                let text = std::mem::take(&mut self.text);
                core.act(move |app| app.add_account(text));
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

pub struct Note {
    label: String,
    note: String,
    done: Option<Box<dyn FnOnce(&mut App, String)>>,
    opened: bool,
}

impl Note {
    /// `label` names the accounts the note is for.
    pub fn new(label: &str, note: String, done: impl FnOnce(&mut App, String) + 'static) -> Self {
        Self { label: label.to_owned(), note, done: Some(Box::new(done)), opened: false }
    }
}

impl Dialog for Note {
    fn title(&self) -> String {
        format!("Edit Note - {}", self.label)
    }

    fn size(&self, ctx: &egui::Context) -> Vec2 {
        if style().modern {
            return modern::size(360.0, modern::about_height(ctx, NOTE, 360.0) + 36.0);
        }
        vec2(380.0, 150.0)
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let place = if style().modern {
            modern::about(ui, modern::body(ui), NOTE)
        } else {
            label(ui, area(16.0, 16.0, 348.0, 32.0), &format!("Note for {}:", self.label));
            area(16.0, 58.0, 348.0, 34.0)
        };
        Field::new("note", &mut self.note)
            .placeholder("Enter a note…")
            .font(font())
            .focus(!self.opened)
            .show(ui, place);
        self.opened = true;
        if side_button(ui, "Clear", area(16.0, 102.0, 51.0, 32.0)) {
            self.note.clear();
        }
        match ButtonRow::wide(&["Save", "Cancel"]).show(ui, 364.0, 102.0) {
            Some(0) => {
                if let Some(done) = self.done.take() {
                    let note = std::mem::take(&mut self.note);
                    core.act(move |app| done(app, note));
                }
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

/// Names and passwords, there is always an empty row at the end.
pub struct ImportPasswords {
    rows: Vec<(String, String)>,
    opened: bool,
}

impl Default for ImportPasswords {
    fn default() -> Self {
        Self { rows: vec![Default::default()], opened: false }
    }
}

/// Reads lines like `name:password`.
fn read_pairs(path: &Path) -> Vec<(String, String)> {
    let text = match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => {
            say!("[ERROR] Failed to read User:Pass file: {error}");
            return Vec::new();
        }
    };
    let pairs = text.trim_start_matches('\u{feff}').lines().filter_map(|line| line.trim().split_once(':'));
    pairs
        .map(|(name, password)| (name.trim().to_owned(), password.trim().to_owned()))
        .filter(|(name, password)| !name.is_empty() && !password.is_empty())
        .collect()
}

impl ImportPasswords {
    fn add_from_file(&mut self, pairs: Vec<(String, String)>) {
        self.rows.retain(|(name, password)| !name.trim().is_empty() || !password.is_empty());
        self.rows.extend(pairs);
        self.rows.push(Default::default());
    }
}

impl Dialog for ImportPasswords {
    fn title(&self) -> String {
        "Import User:Pass".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        if style().modern { modern::size(440.0, 286.0) } else { vec2(460.0, 380.0) }
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        const STEP: f32 = 40.0;
        let modern = style().modern;
        let list = if modern {
            with_scroll_bar(modern::about(ui, modern::body(ui), PASSWORDS))
        } else {
            label(ui, area(16.0, 16.0, 428.0, 15.0), "Import Accounts from Username:Password");
            text::label(
                ui.painter(),
                area(16.0, 41.0, 428.0, 14.0),
                Align2::LEFT_CENTER,
                "Enter one account per row, or import a .txt file of Username:Password lines.",
                Font::regular(10.0),
                style().muted,
            );
            area(16.0, 65.0, 428.0, 257.0)
        };
        let scroll = Scroll::vertical(ui, "rows", list, self.rows.len() as f32 * STEP - 6.0);
        clipped(ui, "rows", scroll.view, |ui| {
            let origin = scroll.origin();
            let width = if modern { list.width() - SCROLL_BAR } else { scroll.view.width() };
            let width = (width - 6.0) / 2.0;
            for (index, (name, password)) in self.rows.iter_mut().enumerate() {
                let top = origin.y + index as f32 * STEP;
                if top + 34.0 < list.min.y || top > list.max.y {
                    continue;
                }
                let focus = index == 0 && !self.opened;
                Field::new(("name", index), name)
                    .placeholder("Username")
                    .font(font())
                    .focus(focus)
                    .show(ui, area(origin.x, top, width.floor(), 34.0));
                Field::new(("password", index), password)
                    .placeholder("Password")
                    .font(font())
                    .secret(true)
                    .show(ui, area(origin.x + width.floor() + 6.0, top, width.ceil(), 34.0));
            }
        });
        scroll.finish(ui);
        self.opened = true;
        let is_empty = |(name, password): &(String, String)| name.trim().is_empty() && password.trim().is_empty();
        if self.rows.last().is_none_or(|(name, _)| !name.trim().is_empty()) {
            self.rows.push(Default::default());
        } else if self.rows.len() > 1
            && self.rows[self.rows.len() - 2].0.trim().is_empty()
            && self.rows.last().is_some_and(is_empty)
        {
            self.rows.pop();
        }

        if side_button(ui, "Import from .txt", area(16.0, 332.0, 101.0, 32.0)) {
            let request = FileRequest::open("Import User:Pass File")
                .filter("Text Files", &["txt"])
                .filter("All Files", &["*"]);
            core.choose_file(request, |app, path| {
                let pairs = read_pairs(&path);
                if pairs.is_empty() {
                    let text = "No valid Username:Password lines were found in that file.";
                    app.core.show_error("No accounts found", text);
                } else if let Some(dialog) = app.core.dialogs.find::<Self>() {
                    dialog.add_from_file(pairs);
                }
            });
        }
        match ButtonRow::wide(&["Import", "Cancel"]).show(ui, 444.0, 332.0) {
            Some(0) => {
                let pairs: Vec<(String, String)> = self
                    .rows
                    .iter()
                    .map(|(name, password)| (name.trim().to_owned(), password.clone()))
                    .filter(|(name, password)| !name.is_empty() && !password.is_empty())
                    .collect();
                if pairs.is_empty() {
                    let text = "Enter at least one Username:Password pair.";
                    core.open(Message::error("Missing Info", text));
                    return true;
                }
                core.act(move |app| app.import_passwords(pairs));
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_a_file_are_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("list.txt");
        fs::write(&path, "\u{feff}a:1\r\n b : 2:3 \nnothing\n:x\nc:\n").unwrap();
        assert_eq!(read_pairs(&path), [("a".into(), "1".into()), ("b".into(), "2:3".into())]);
        assert!(read_pairs(&folder.path().join("missing")).is_empty());
    }
}
