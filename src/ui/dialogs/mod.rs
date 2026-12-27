//! Windows that ask for something.

mod accounts;
mod auto_rejoin;
mod games;
mod message;
mod private_servers;

use std::any::Any;

use egui::{Align2, Key, Rect, Sense, Ui, Vec2, pos2, vec2};

pub use accounts::{AccountCreator, ImportCookies, ImportPasswords, Javascript, Note};
pub use auto_rejoin::RejoinSetup;
pub use games::GamesSelector;
pub use message::{Choice, Input, Message};
pub use private_servers::PrivateServers;

use super::app::Core;
use super::fonts::Font;
use super::style::style;
use super::text;
use super::widgets::{Button, FIELD_FONT, area, button, resize_handle};
use super::window::{WindowKey, WindowSpec};

pub trait Dialog: Any {
    fn title(&self) -> String;

    /// Size of the contents. The window follows when it changes.
    fn size(&self, ctx: &egui::Context) -> Vec2;

    /// `Some` lets the user resize the window.
    fn min_size(&self) -> Option<Vec2> {
        None
    }

    /// Whether the corner that resizes the window is shown.
    fn resize_handle(&self) -> bool {
        false
    }

    /// Whether the other windows wait until it is closed.
    fn modal(&self) -> bool {
        true
    }

    /// Draws the contents. Returns `false` to close the window.
    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool;

    /// The user wants to close it without an answer. Returns whether that is possible.
    fn dismiss(&mut self, _core: &mut Core) -> bool {
        true
    }
}

struct Entry {
    id: u64,
    owner: WindowKey,
    /// Size chosen by the user.
    size: Option<Vec2>,
    /// Empty while it is shown.
    content: Option<Box<dyn Dialog>>,
}

/// The open dialogs, oldest first.
#[derive(Default)]
pub struct Dialogs {
    entries: Vec<Entry>,
    next: u64,
}

impl Dialogs {
    pub(super) fn open(&mut self, window: WindowKey, content: Box<dyn Dialog>) {
        self.next += 1;
        // A dialog that waits has to stay behind the new one.
        let waiting = self.entries.iter().rev().find(|entry| {
            entry.content.as_ref().is_none_or(|content| content.modal())
        });
        let owner = waiting.map_or(window, |entry| WindowKey::Dialog(entry.id));
        let owner = if matches!(owner, WindowKey::Splash | WindowKey::MouseNote) { WindowKey::Main } else { owner };
        self.entries.push(Entry { id: self.next, owner, size: None, content: Some(content) });
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The newest open dialog of a kind.
    pub fn find<T: Dialog>(&mut self) -> Option<&mut T> {
        self.entries.iter_mut().rev().find_map(|entry| {
            let content: &mut dyn Any = &mut **entry.content.as_mut()?;
            content.downcast_mut()
        })
    }

    /// Takes the newest dialog of a kind out, so it can use everything the program has.
    pub(super) fn take_out<T: Dialog>(&mut self) -> Option<(u64, Box<T>)> {
        let is_kind = |entry: &&mut Entry| {
            let content: Option<&dyn Any> = entry.content.as_deref().map(|content| content as &dyn Any);
            content.is_some_and(|content| content.is::<T>())
        };
        let entry = self.entries.iter_mut().rev().find(is_kind)?;
        let content: Box<dyn Any> = entry.content.take()?;
        Some((entry.id, content.downcast().ok()?))
    }

    pub(super) fn put_in(&mut self, id: u64, content: Box<dyn Dialog>) {
        self.put_back(id, content, true);
    }

    /// Closes every dialog of a kind.
    pub fn close<T: Dialog>(&mut self) {
        self.entries.retain(|entry| {
            let content: Option<&dyn Any> = entry.content.as_deref().map(|content| content as &dyn Any);
            !content.is_some_and(|content| content.is::<T>())
        });
    }

    pub(super) fn windows(&self, ctx: &egui::Context) -> Vec<WindowSpec> {
        let specs = self.entries.iter().filter_map(|entry| {
            let content = entry.content.as_ref()?;
            let size = entry.size.unwrap_or_else(|| content.size(ctx));
            let mut spec = WindowSpec::dialog(entry.id, content.title(), size, entry.owner);
            spec.min_size = content.min_size();
            spec.resizable = spec.min_size.is_some();
            spec.modal = content.modal();
            Some(spec)
        });
        specs.collect()
    }

    pub(super) fn resized(&mut self, id: u64, size: Vec2) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id)
            && entry.content.as_ref().is_some_and(|content| content.min_size().is_some())
        {
            entry.size = Some(size);
        }
    }

    fn take(&mut self, id: u64) -> Option<Box<dyn Dialog>> {
        self.entries.iter_mut().find(|entry| entry.id == id)?.content.take()
    }

    /// Puts a dialog back, or closes it together with the windows it owns.
    fn put_back(&mut self, id: u64, content: Box<dyn Dialog>, keep: bool) {
        if keep {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
                entry.content = Some(content);
            }
            return;
        }
        let owner = self.entries.iter().find(|entry| entry.id == id).map(|entry| entry.owner);
        self.entries.retain(|entry| entry.id != id);
        for entry in &mut self.entries {
            if entry.owner == WindowKey::Dialog(id)
                && let Some(owner) = owner
            {
                entry.owner = owner;
            }
        }
    }

    pub(super) fn show(core: &mut Core, id: u64, ui: &mut Ui) {
        let Some(mut content) = core.dialogs.take(id) else { return };
        ui.painter().rect_filled(ui.max_rect(), 0.0, style().bg);
        let mut keep = content.show(core, ui);
        if content.resize_handle() {
            let window = ui.max_rect();
            let change = resize_handle(ui, window);
            if change != Vec2::ZERO
                && let Some(entry) = core.dialogs.entries.iter_mut().find(|entry| entry.id == id)
            {
                entry.size = Some((window.size() + change).max(content.min_size().unwrap_or_default()));
            }
        }
        if keep && !core.menu_is_open() && ui.input(|input| input.key_pressed(Key::Escape)) {
            keep = !content.dismiss(core);
        }
        core.dialogs.put_back(id, content, keep);
    }

    pub(super) fn dismiss(core: &mut Core, id: u64) {
        let Some(mut content) = core.dialogs.take(id) else { return };
        let keep = !content.dismiss(core);
        core.dialogs.put_back(id, content, keep);
    }
}

/// The buttons at the bottom of a dialog.
pub(crate) struct ButtonRow<'a> {
    pub labels: &'a [&'a str],
    /// Room left and right of the text.
    pub padding: f32,
    pub gap: f32,
    /// Pressed with the enter key.
    pub default: Option<usize>,
    /// Gets the keyboard now.
    pub focus: Option<usize>,
}

impl<'a> ButtonRow<'a> {
    /// Like the original's own dialogs.
    pub fn wide(labels: &'a [&'a str]) -> Self {
        Self { labels, padding: 12.0, gap: 10.0, default: Some(0), focus: None }
    }

    /// Like message boxes.
    pub fn compact(labels: &'a [&'a str]) -> Self {
        Self { labels, padding: 8.0, gap: 6.0, default: Some(0), focus: None }
    }

    pub fn default(mut self, default: Option<usize>) -> Self {
        self.default = default;
        self
    }

    /// Draws the buttons so the last one ends at `right`. Returns the one that was pressed.
    pub fn show(self, ui: &mut Ui, right: f32, top: f32) -> Option<usize> {
        let mut pressed = None;
        let mut any_focus = false;
        let mut x = right;
        for (index, label) in self.labels.iter().enumerate().rev() {
            let button = button(label).id(("row", index)).padding(self.padding);
            let width = button.width(ui.painter());
            x -= width;
            let response = button.show(ui, area(x, top, width, 32.0));
            x -= self.gap;
            if self.focus == Some(index) {
                response.request_focus();
            }
            any_focus |= response.has_focus();
            if response.clicked() {
                pressed = Some(index);
            }
        }
        if pressed.is_none() && !any_focus && ui.input(|input| input.key_pressed(Key::Enter)) {
            pressed = self.default;
        }
        pressed
    }
}

/// A button with the size buttons have in dialogs.
pub(crate) fn dialog_button(text: &str) -> Button<'_> {
    button(text).padding(12.0)
}

/// Tabs above the pages of a dialog. Returns the one that was clicked.
pub(crate) fn tab_bar(ui: &Ui, left: f32, top: f32, names: &[&str], selected: usize) -> Option<usize> {
    const TAB: Vec2 = vec2(102.0, 29.0);
    let s = style();
    let mut clicked = None;
    for (index, name) in names.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(left + index as f32 * TAB.x, top), TAB);
        let response = ui.interact(rect, ui.scope_id().with(("tab", *name)), Sense::click());
        let (back, color) = if index == selected { (s.select, s.text) } else { (s.input, s.muted) };
        ui.painter().rect_filled(rect, 0.0, s.line);
        let inside = Rect::from_min_max(rect.min + vec2(1.0, 1.0), pos2(rect.max.x - 1.0, rect.max.y));
        ui.painter().rect_filled(inside, 0.0, back);
        text::label(ui.painter(), rect, Align2::CENTER_CENTER, name, FIELD_FONT, color);
        if response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

/// Width of a text without a window, for the size of a dialog.
pub(crate) fn text_width(ctx: &egui::Context, text: &str, font: Font) -> f32 {
    let galley = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.id(), egui::Color32::WHITE));
    galley.size().x.ceil()
}

/// Splits a text into lines that are at most `width` wide.
pub(crate) fn wrap(ctx: &egui::Context, text: &str, font: Font, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            let longer = format!("{line}{word}");
            if text_width(ctx, longer.trim_end(), font) <= width {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line).trim_end().to_owned());
            }
            // A single word can be wider than the whole line, for example a path.
            for letter in word.chars() {
                line.push(letter);
                if text_width(ctx, line.trim_end(), font) > width && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, letter.to_string()));
                }
            }
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

/// Paints lines of text from the top left corner of an area.
pub(crate) fn paint_lines(ui: &Ui, x: f32, y: f32, lines: &[String], font: Font, color: egui::Color32) {
    for (index, line) in lines.iter().enumerate() {
        let row = area(x, y + index as f32 * font.line_height(), 0.0, font.line_height());
        text::label(ui.painter(), row, egui::Align2::LEFT_TOP, line, font, color);
    }
}
