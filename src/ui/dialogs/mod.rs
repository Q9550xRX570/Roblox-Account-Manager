//! Windows that ask for something.

mod account_picker;
mod accounts;
mod anti_afk;
mod auto_hide;
mod auto_rejoin;
mod bitwarden;
mod color;
mod friends;
mod games;
mod message;
pub(crate) mod modern;
mod private_servers;
mod same_server;
mod schedule;
mod update;

use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::{Align2, Key, Rect, Sense, Ui, Vec2, pos2, vec2};

pub use accounts::{ImportCookies, ImportPasswords, Javascript, Note};
pub use anti_afk::AntiAfkAccounts;
pub use auto_hide::AutoHide;
pub use auto_rejoin::RejoinSetup;
pub use bitwarden::BitwardenLogins;
pub use color::ColorPicker;
pub use friends::Friends;
pub use games::{AddFavorite, GamesSelector, LONGEST_NAME};
pub(crate) use message::paint_warning;
pub use message::{Choice, Input, Message};
pub use private_servers::PrivateServers;
pub use same_server::SameServerProgress;
pub use schedule::ScheduleWindow;
pub use update::Update;

use super::app::Core;
use crate::core::language::{self, Language};
use super::fonts::Font;
use super::pages::modern::FromRight;
use super::style::style;
use super::text;
pub(crate) use super::text::{paint_lines, text_width, wrap};
use super::widgets::{Button, FIELD_FONT, Look, area, button, resize_handle};
use super::window::{WindowKey, WindowSpec};

pub trait Dialog: Any {
    fn title(&self) -> String;

    /// Size of the window without the frame of Windows. The window follows when it changes.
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

/// Where a window begins to count its requests. One of the same kind that was closed can still wait for an answer, which
/// must not reach the new one.
fn first_turn() -> u64 {
    static TURNS: AtomicU64 = AtomicU64::new(0);
    TURNS.fetch_add(1 << 20, Ordering::Relaxed)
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
    /// Which window a closed dialog belonged to. What it opens at its end belongs there as well.
    closed: HashMap<u64, WindowKey>,
}

impl Dialogs {
    pub(super) fn open(&mut self, window: WindowKey, content: Box<dyn Dialog>) {
        self.next += 1;
        // A dialog that waits has to stay behind the new one.
        let waiting =
            self.entries.iter().rev().find(|entry| entry.content.as_ref().is_none_or(|content| content.modal()));
        let owner = waiting.map_or(window, |entry| WindowKey::Dialog(entry.id));
        let owner = if owner == WindowKey::MouseNote { WindowKey::Main } else { owner };
        let owner = self.open_owner(owner);
        self.entries.push(Entry { id: self.next, owner, size: None, content: Some(content) });
    }

    /// The window that is really there for an owner. A window without one can end up behind the main window, which
    /// takes no clicks then.
    fn open_owner(&self, mut owner: WindowKey) -> WindowKey {
        while let WindowKey::Dialog(id) = owner
            && !self.entries.iter().any(|entry| entry.id == id)
        {
            owner = self.closed.get(&id).copied().unwrap_or(WindowKey::Main);
        }
        owner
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
        let closed = &mut self.closed;
        self.entries.retain(|entry| {
            let content: Option<&dyn Any> = entry.content.as_deref().map(|content| content as &dyn Any);
            let closes = content.is_some_and(|content| content.is::<T>());
            if closes {
                closed.insert(entry.id, entry.owner);
            }
            !closes
        });
    }

    pub(super) fn windows(&self, ctx: &egui::Context) -> Vec<WindowSpec> {
        let specs = self.entries.iter().filter_map(|entry| {
            let content = entry.content.as_ref()?;
            let size = entry.size.unwrap_or_else(|| content.size(ctx)).max(content.min_size().unwrap_or_default());
            let mut spec = WindowSpec::dialog(entry.id, content.title(), size, self.open_owner(entry.owner));
            // The modern interface paints the frame itself.
            spec.framed = !style().modern;
            spec.rounded = style().modern;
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
        if let Some(owner) = owner {
            self.closed.insert(id, owner);
        }
        for entry in &mut self.entries {
            if entry.owner == WindowKey::Dialog(id)
                && let Some(owner) = owner
            {
                entry.owner = owner;
            }
        }
    }

    pub(super) fn show(core: &mut Core, id: u64, ui: &mut Ui) {
        let Some(mut content) = core.dialogs.take(id) else {
            return;
        };
        let modern = style().modern;
        let closed = modern && modern::frame(ui, &content.title());
        if !modern {
            ui.painter().rect_filled(ui.max_rect(), 0.0, style().bg);
        }
        let mut keep = content.show(core, ui);
        if keep && closed {
            keep = !content.dismiss(core);
        }
        // Without the frame of Windows there is only the corner.
        if content.resize_handle() || modern && content.min_size().is_some() {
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
        let Some(mut content) = core.dialogs.take(id) else {
            return;
        };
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
    /// Has the color of the theme in the modern interface.
    pub main: Option<usize>,
    /// Deletes something, it is red in the modern interface.
    pub danger: Option<usize>,
    /// How many of the last ones are at the left end in the modern interface.
    pub aside: usize,
    /// These cannot be pressed now.
    pub disabled: &'a [usize],
}

impl<'a> ButtonRow<'a> {
    /// Like the original's own dialogs.
    pub fn wide(labels: &'a [&'a str]) -> Self {
        Self {
            labels,
            padding: 12.0,
            gap: 10.0,
            default: Some(0),
            focus: None,
            main: Some(0),
            danger: None,
            aside: 0,
            disabled: &[],
        }
    }

    /// Like message boxes.
    pub fn compact(labels: &'a [&'a str]) -> Self {
        Self { padding: 8.0, gap: 6.0, ..Self::wide(labels) }
    }

    pub fn default(mut self, default: Option<usize>) -> Self {
        self.default = default;
        self
    }

    pub fn disabled(mut self, disabled: &'a [usize]) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draws the buttons so the last one ends at `right`. Returns the one that was pressed. In the
    /// modern interface they have their own place, and the first one is at the right end.
    pub fn show(self, ui: &mut Ui, right: f32, top: f32) -> Option<usize> {
        let mut pressed = None;
        let mut any_focus = false;
        let mut after = |index: usize, response: egui::Response| {
            if self.focus == Some(index) {
                response.request_focus();
            }
            any_focus |= response.has_focus();
            if response.clicked() {
                pressed = Some(index);
            }
        };
        if style().modern {
            let mut row = FromRight::new(modern::foot(ui));
            let mut left = modern::foot(ui).min.x;
            for index in 0..self.labels.len() {
                let button = self.modern_button(index);
                let width = button.width(ui.painter());
                let place = if index >= self.labels.len() - self.aside {
                    left += width + 8.0;
                    area(left - width - 8.0, row.rest().min.y, width, modern::BUTTON)
                } else {
                    row.place(width.max(76.0))
                };
                after(index, button.show(ui, place));
            }
        } else {
            let mut x = right;
            for (index, label) in self.labels.iter().enumerate().rev() {
                let button = button(label).id(("row", index)).padding(self.padding);
                let button = button.enabled(!self.disabled.contains(&index));
                let width = button.width(ui.painter());
                x -= width;
                after(index, button.show(ui, area(x, top, width, 32.0)));
                x -= self.gap;
            }
        }
        if pressed.is_none() && !any_focus && ui.input(|input| input.key_pressed(Key::Enter)) {
            pressed = self.default.filter(|index| !self.disabled.contains(index));
        }
        pressed
    }

    fn modern_button(&self, index: usize) -> Button<'a> {
        let enabled = !self.disabled.contains(&index);
        let button = button(self.labels[index]).id(("row", index)).padding(15.0).enabled(enabled);
        if self.danger == Some(index) {
            button.look(Look::Erase)
        } else if self.main == Some(index) && enabled {
            button.look(Look::Accent).font(Font::bold(11.0)).radius(modern::BUTTON / 2.0)
        } else {
            button.look(Look::Clear)
        }
    }
}

/// A button with the size buttons have in dialogs.
pub(crate) fn dialog_button(text: &str) -> Button<'_> {
    button(text).padding(12.0)
}

/// A button at the left end of the last row. `place` is the one of the classic interface.
pub(crate) fn side_button(ui: &mut Ui, label: &str, place: Rect) -> bool {
    if !style().modern {
        let button = dialog_button(label);
        // The places are made for the English words.
        let width = if language::current() == Language::English { 0.0 } else { button.width(ui.painter()) };
        return button.show(ui, place.with_max_x(place.max.x.max(place.min.x + width))).clicked();
    }
    let button = button(label).padding(15.0).look(Look::Clear);
    let foot = modern::foot(ui);
    let place = foot.with_max_x(foot.min.x + button.width(ui.painter()));
    button.show(ui, place).clicked()
}

/// Tabs above the pages of a dialog. Returns the one that was clicked.
pub(crate) fn tab_bar(ui: &mut Ui, left: f32, top: f32, names: &[&str], selected: usize) -> Option<usize> {
    const TAB: Vec2 = vec2(102.0, 29.0);
    let s = style();
    let mut clicked = None;
    let mut x = left;
    for (index, name) in names.iter().enumerate() {
        if s.modern {
            let tab = button(name).look(Look::GroupTab(index == selected)).font(Font::regular(11.0)).padding(14.0);
            let width = tab.width(ui.painter());
            if tab.show(ui, area(x, top, width, 28.0)).clicked() {
                clicked = Some(index);
            }
            x += width + 4.0;
            continue;
        }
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

#[cfg(test)]
mod tests {
    use crate::ui::dialogs::Message;
    use crate::ui::headless::testing;
    use crate::ui::host::Shell;
    use crate::ui::pages::Page;
    use crate::ui::window::{WindowKey, WindowNews};

    #[test]
    fn a_dialog_opened_by_a_closing_one_stays_above_its_window() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.app.detach(Page::Console);
        stage.settle();
        for window in [WindowKey::Main, WindowKey::Page(Page::Console)] {
            stage.app.core.window = window;
            // Three questions, each one is asked when the one before is answered.
            stage.app.core.open(Message::information("1", "Text").then(|app| {
                app.core.open(Message::information("2", "Text").then(|app| app.core.show_info("3", "Text")));
            }));
            for title in ["1", "2", "3"] {
                stage.settle();
                assert_eq!(stage.titles(), [title]);
                let key = stage.dialog();
                let specs = stage.app.windows(&stage.windows[&key].ctx);
                let spec = specs.iter().find(|spec| spec.key == key).unwrap();
                assert_eq!(spec.owner, Some(window), "{title}");
                let enter = |pressed| egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                stage.frame(key, &[enter(true)]);
                stage.frame(key, &[enter(false)]);
            }
            stage.settle();
            assert!(stage.titles().is_empty());
        }
        stage.app.news(WindowKey::Main, WindowNews::Focused(true));
    }
}
