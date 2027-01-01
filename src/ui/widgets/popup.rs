//! Menus, drop-down lists and tooltips. They are drawn inside of the window that
//! opened them.

use egui::{
    Align2, Area, AsIdSalt, EventFilter, Id, Key, Order, Pos2, Rect, Response, Sense, Shape, Ui, Vec2, pos2, vec2,
};

use super::button::chevron;
use super::{area, framed};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::core::language::{shown, verbatim};
use crate::ui::text::{self, Elide};

const FONT: Font = Font::regular(11.0);
const ROW: f32 = 23.0;
const LINE: f32 = 5.0;
/// Room for the check marks, when a menu has any.
const CHECK: f32 = 16.0;

enum Kind<A> {
    Line,
    Action(Option<A>),
    Menu(Menu<A>),
}

pub struct MenuEntry<A> {
    text: String,
    enabled: bool,
    /// `None` for entries that cannot be checked.
    checked: Option<bool>,
    kind: Kind<A>,
    tip: String,
    shortcut: &'static str,
    /// A name the user has given, it is never translated.
    is_name: bool,
}

impl<A> MenuEntry<A> {
    pub fn enabled(&mut self, enabled: bool) -> &mut Self {
        self.enabled = enabled;
        self
    }

    pub fn checked(&mut self, checked: bool) -> &mut Self {
        self.checked = Some(checked);
        self
    }

    pub fn tip(&mut self, tip: &str) -> &mut Self {
        self.tip = tip.to_owned();
        self
    }

    /// The text is a name the user has given.
    pub fn name(&mut self) -> &mut Self {
        self.is_name = true;
        self
    }

    fn words(&self) -> std::borrow::Cow<'_, str> {
        if self.is_name { self.text.as_str().into() } else { shown(&self.text) }
    }

    /// Shows the keys that do the same.
    pub fn shortcut(&mut self, keys: &'static str) -> &mut Self {
        self.shortcut = keys;
        self
    }
}

/// The entries of a menu. `A` is what happens when one is picked.
pub struct Menu<A> {
    entries: Vec<MenuEntry<A>>,
}

impl<A> Default for Menu<A> {
    fn default() -> Self {
        Self { entries: Vec::new() }
    }
}

impl<A> Menu<A> {
    fn push(&mut self, text: String, kind: Kind<A>) -> &mut MenuEntry<A> {
        self.entries.push(MenuEntry { text, enabled: true, checked: None, kind, tip: String::new(), shortcut: "", is_name: false });
        self.entries.last_mut().expect("just added")
    }

    pub fn add(&mut self, text: impl Into<String>, action: A) -> &mut MenuEntry<A> {
        self.push(text.into(), Kind::Action(Some(action)))
    }

    pub fn sub(&mut self, text: impl Into<String>, menu: Self) -> &mut MenuEntry<A> {
        self.push(text.into(), Kind::Menu(menu))
    }

    pub fn line(&mut self) {
        self.push(String::new(), Kind::Line);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn size(&self, ui: &Ui) -> Vec2 {
        let widest = |get: fn(&MenuEntry<A>) -> std::borrow::Cow<'_, str>| {
            let words: Vec<_> = self.entries.iter().map(get).collect();
            verbatim(|| words.iter().map(|words| text::width(ui.painter(), words, FONT).ceil()).fold(0.0, f32::max))
        };
        let shortcut = widest(|entry| entry.shortcut.into());
        let room = if shortcut > 0.0 { shortcut + 20.0 } else { 0.0 };
        let height: f32 = self.entries.iter().map(MenuEntry::height).sum();
        vec2(widest(MenuEntry::words) + room + 34.0 + self.indent(), height + 6.0)
    }

    fn indent(&self) -> f32 {
        if self.entries.iter().any(|entry| entry.checked.is_some()) { CHECK } else { 0.0 }
    }
}

impl<A> MenuEntry<A> {
    fn height(&self) -> f32 {
        if matches!(self.kind, Kind::Line) { LINE } else { ROW }
    }
}

/// A menu on the screen.
pub struct OpenMenu<A> {
    menu: Menu<A>,
    at: Pos2,
    /// Height of what opened the menu. The menu goes above it when there is no room below.
    above: f32,
    /// The marked entry of every open level.
    path: Vec<usize>,
    /// The click that opened the menu does not count.
    fresh: bool,
    last_mouse: Pos2,
    /// What the keyboard asked for before the menu was drawn.
    command: Option<Command>,
}

pub enum MenuResult<A> {
    Open(OpenMenu<A>),
    Picked(A),
    Closed,
}

impl<A> OpenMenu<A> {
    pub fn new(menu: Menu<A>, at: Pos2) -> Self {
        Self { menu, at, above: 0.0, path: Vec::new(), fresh: true, last_mouse: Pos2::ZERO, command: None }
    }

    /// A menu that belongs to a control.
    pub fn for_control(menu: Menu<A>, control: Rect) -> Self {
        Self { above: control.height(), ..Self::new(menu, control.left_bottom()) }
    }

    /// Draws the menu and handles the mouse and the keyboard.
    pub fn show(mut self, ui: &Ui) -> MenuResult<A> {
        let screen = ui.ctx().content_rect();
        let mouse = ui.input(|input| input.pointer.hover_pos());
        let moved = mouse.is_some_and(|mouse| mouse != self.last_mouse);
        self.last_mouse = mouse.unwrap_or(self.last_mouse);

        let mut levels: Vec<Rect> = Vec::new();
        let mut picked = false;
        let mut menu = &self.menu;
        let mut at = self.at;
        let mut path = self.path.clone();
        for level in 0.. {
            let size = menu.size(ui);
            if level == 0 && self.above > 0.0 && at.y + size.y > screen.max.y {
                at.y -= self.above + size.y;
            }
            // Submenus switch to the other side when there is no room.
            if let Some(parent) = levels.last()
                && at.x + size.x > screen.max.x
            {
                at.x = parent.min.x - size.x + 1.0;
            }
            let corner = pos2(
                at.x.min(screen.max.x - size.x).max(screen.min.x),
                at.y.min(screen.max.y - size.y).max(screen.min.y),
            );
            let rect = Rect::from_min_size(corner, size);
            let marked = path.get(level).copied();
            let id = Id::unique(("menu", level));
            let mut tops = Vec::with_capacity(menu.entries.len());
            let hovered = Area::new(id)
                .order(Order::Foreground)
                .fixed_pos(corner)
                .constrain(false)
                .fade_in(false)
                .show(ui.ctx(), |ui| {
                    ui.allocate_rect(rect, Sense::click_and_drag());
                    paint(ui, menu, rect, marked, &mut tops)
                })
                .inner;
            if moved && hovered.is_some() && hovered != marked {
                path.truncate(level);
                path.extend(hovered);
            }
            levels.push(rect);
            let Some(index) = path.get(level).copied() else { break };
            let Some(MenuEntry { kind: Kind::Menu(sub), enabled: true, .. }) = menu.entries.get(index) else {
                break;
            };
            at = pos2(rect.max.x - 1.0, rect.min.y + tops[index] - 3.0);
            menu = sub;
        }

        let (released, pressed) =
            ui.input(|input| (input.pointer.any_released(), input.pointer.any_pressed()));
        let inside = mouse.is_some_and(|mouse| levels.iter().any(|rect| rect.contains(mouse)));
        let mut close = pressed && !inside && !self.fresh;
        if released && inside && !self.fresh {
            picked = true;
        }
        if !pressed && !released {
            self.fresh = false;
        }
        self.path = path;
        match self.command.take().or_else(|| self.keys(ui)) {
            Some(Command::Close) => close = true,
            Some(Command::Pick) => picked = true,
            None => {}
        }
        if picked && let Some(action) = take_action(&mut self.menu, &self.path) {
            ui.ctx().request_repaint();
            return MenuResult::Picked(action);
        }
        if close || !ui.input(|input| input.focused) {
            ui.ctx().request_repaint();
            return MenuResult::Closed;
        }
        MenuResult::Open(self)
    }

    /// Gets the keys before anything below the menu is drawn, so nothing else uses them. Only shortcuts
    /// with Ctrl go on, the menus of text fields name them.
    pub fn take_keys(&mut self, ui: &Ui) {
        self.command = self.keys(ui);
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                egui::Event::Text(_) => false,
                egui::Event::Key { pressed, modifiers, .. } => !pressed || modifiers.command,
                _ => true,
            });
        });
    }

    fn keys(&mut self, ui: &Ui) -> Option<Command> {
        let pressed = |key: Key| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
        if pressed(Key::Escape) || pressed(Key::ArrowLeft) && self.path.len() <= 1 {
            return Some(Command::Close);
        }
        if pressed(Key::ArrowLeft) {
            self.path.pop();
        }
        if pressed(Key::ArrowRight) && self.entry().is_some_and(|entry| matches!(entry.kind, Kind::Menu(_))) {
            self.path.push(0);
        }
        for (key, forward) in [(Key::ArrowDown, true), (Key::ArrowUp, false)] {
            if pressed(key) {
                self.step(forward);
            }
        }
        (pressed(Key::Enter) || pressed(Key::Space)).then_some(Command::Pick)
    }

    fn level(&self) -> &Menu<A> {
        let mut menu = &self.menu;
        for index in &self.path[..self.path.len().saturating_sub(1)] {
            if let Some(MenuEntry { kind: Kind::Menu(sub), .. }) = menu.entries.get(*index) {
                menu = sub;
            }
        }
        menu
    }

    fn entry(&self) -> Option<&MenuEntry<A>> {
        self.level().entries.get(*self.path.last()?)
    }

    fn step(&mut self, forward: bool) {
        let entries = &self.level().entries;
        let usable: Vec<usize> =
            (0..entries.len()).filter(|index| !matches!(entries[*index].kind, Kind::Line)).collect();
        if usable.is_empty() {
            return;
        }
        let current = self.path.last().and_then(|marked| usable.iter().position(|index| index == marked));
        let next = match (current, forward) {
            (Some(at), true) => (at + 1) % usable.len(),
            (Some(at), false) => (at + usable.len() - 1) % usable.len(),
            (None, true) => 0,
            (None, false) => usable.len() - 1,
        };
        self.path.pop();
        self.path.push(usable[next]);
    }
}

enum Command {
    Close,
    Pick,
}

fn take_action<A>(menu: &mut Menu<A>, path: &[usize]) -> Option<A> {
    let (first, rest) = path.split_first()?;
    let entry = menu.entries.get_mut(*first).filter(|entry| entry.enabled)?;
    match &mut entry.kind {
        Kind::Action(action) if rest.is_empty() => action.take(),
        Kind::Menu(sub) => take_action(sub, rest),
        _ => None,
    }
}

/// Returns the entry under the mouse. `tops` gets the position of every entry.
fn paint<A>(ui: &Ui, menu: &Menu<A>, rect: Rect, marked: Option<usize>, tops: &mut Vec<f32>) -> Option<usize> {
    let s = style();
    let painter = ui.painter();
    framed(painter, rect, s.solid_panel, s.line);
    let indent = menu.indent();
    let mouse = ui.input(|input| input.pointer.hover_pos());
    let mut top = 3.0;
    let mut hovered = None;
    for (index, entry) in menu.entries.iter().enumerate() {
        let row = area(rect.min.x + 1.0, rect.min.y + top, rect.width() - 2.0, entry.height());
        tops.push(top);
        top += entry.height();
        if matches!(entry.kind, Kind::Line) {
            painter.rect_filled(area(row.min.x, row.min.y + 2.0, row.width(), 1.0), 0.0, s.line);
            continue;
        }
        let under = mouse.is_some_and(|mouse| row.contains(mouse));
        if under {
            hovered = Some(index);
        }
        if marked == Some(index) {
            painter.rect_filled(row, 0.0, s.solid_select);
        }
        let color = if entry.enabled { s.text } else { s.muted };
        let label = Rect::from_min_max(pos2(row.min.x + 12.0 + indent, row.min.y), row.max);
        text::finished(painter, label, Align2::LEFT_CENTER, &entry.words(), FONT, color);
        if !entry.shortcut.is_empty() {
            let right = Rect::from_min_max(row.min, pos2(row.max.x - 20.0, row.max.y));
            text::label(painter, right, Align2::RIGHT_CENTER, entry.shortcut, FONT, color);
        }
        if entry.checked == Some(true) {
            let at = pos2(row.min.x + 14.0, row.center().y);
            let mark = vec![at + vec2(-4.0, 0.0), at + vec2(-1.5, 2.5), at + vec2(3.5, -3.0)];
            painter.add(Shape::line(mark, egui::Stroke::new(1.3, color)));
        }
        if matches!(entry.kind, Kind::Menu(_)) {
            let at = pos2(row.max.x - 11.0, row.center().y);
            let mark = vec![at + vec2(-2.0, -3.5), at + vec2(1.5, 0.0), at + vec2(-2.0, 3.5)];
            painter.add(Shape::line(mark, egui::Stroke::new(1.1, color)));
        }
        if under && !entry.tip.is_empty() {
            show_tip(ui, &entry.tip);
        }
    }
    hovered
}

/// The field of a drop-down list, without the list.
fn paint_field(ui: &Ui, rect: Rect, label: &str, font: Font, enabled: bool, focused: bool) {
    let s = style();
    framed(ui.painter(), rect, s.input, if focused { s.accent } else { s.line });
    let color = if enabled { s.text } else { s.muted };
    let inner = Rect::from_min_max(pos2(rect.min.x + 9.0, rect.min.y), pos2(rect.max.x - 24.0, rect.max.y));
    text::elided(ui.painter(), inner, Align2::LEFT_CENTER, label, font, color, Elide::Right);
    chevron(ui.painter(), pos2(rect.max.x - 13.0, rect.center().y), color);
}

/// A drop-down list. Returns the new choice. Nothing is chosen yet when `selected` is too large.
pub fn combo<T: AsRef<str>>(
    ui: &Ui,
    salt: impl AsIdSalt,
    rect: Rect,
    options: &[T],
    selected: usize,
    font: Font,
    enabled: bool,
) -> Option<usize> {
    let id = ui.scope_id().with(("combo", salt));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    let label = options.get(selected).map_or("", AsRef::as_ref);
    paint_field(ui, rect, label, font, enabled, response.has_focus());

    let below = |row: usize| if row < options.len() { row + 1 } else { 0 };
    let above = |row: usize| row.min(options.len()).saturating_sub(1);
    let open_id = id.with("open");
    let was_open = ui.data(|data| data.get_temp::<usize>(open_id));
    let mut marked = was_open;
    if response.clicked() {
        response.request_focus();
        marked = if was_open.is_some() { None } else { Some(selected) };
    }
    if response.has_focus() {
        // Otherwise the arrow keys would also go to the next control.
        let arrows = EventFilter { vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
    }
    if marked.is_none() && response.has_focus() {
        // The arrow keys change the choice directly.
        let step = |key| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
        if step(Key::ArrowDown) && below(selected) < options.len() {
            return Some(below(selected));
        }
        if step(Key::ArrowUp) && above(selected) < options.len().min(selected) {
            return Some(above(selected));
        }
    }
    let Some(mut current) = marked else {
        ui.data_mut(|data| data.remove_temp::<usize>(open_id));
        return None;
    };

    let row = (font.line_height() + 6.0).max(22.0);
    let visible = options.len().clamp(1, 10) as f32;
    let screen = ui.ctx().content_rect();
    let height = visible * row + 2.0;
    let top = if rect.max.y + height > screen.max.y { rect.min.y - height } else { rect.max.y };
    let list = area(rect.min.x, top.max(screen.min.y), rect.width(), height);
    let mut picked = None;
    let area_id = Id::unique(("combo list", id));
    Area::new(area_id).order(Order::Foreground).fixed_pos(list.min).constrain(false).fade_in(false).show(
        ui.ctx(),
        |ui| {
            ui.allocate_rect(list, Sense::click_and_drag());
            let s = style();
            framed(ui.painter(), list, s.solid_panel, s.line);
            let rows = super::Rows {
                height: row,
                count: options.len(),
                reveal: was_open.is_none().then_some(selected),
            };
            let moved = ui.input(|input| input.pointer.delta() != Vec2::ZERO);
            rows.show(ui, "options", list.shrink(1.0), |ui, index, rect| {
                let response = ui.interact(rect, ui.scope_id().with(index), Sense::click());
                if response.hovered() && moved {
                    current = index;
                }
                if current == index {
                    ui.painter().rect_filled(rect, 0.0, s.solid_select);
                }
                let label = rect.shrink2(vec2(6.0, 0.0));
                let option = options[index].as_ref();
                text::elided(ui.painter(), label, Align2::LEFT_CENTER, option, font, s.text, Elide::Right);
                if response.clicked() {
                    picked = Some(index);
                }
            });
        },
    );
    let mut close = picked.is_some();
    let pressed = |key| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
    if pressed(Key::ArrowDown) {
        current = below(current).min(options.len().saturating_sub(1));
    }
    if pressed(Key::ArrowUp) {
        current = above(current);
    }
    if pressed(Key::Enter) {
        picked = Some(current);
        close = true;
    }
    let outside = ui.input(|input| {
        input.pointer.any_pressed()
            && input.pointer.interact_pos().is_some_and(|at| !list.contains(at) && !rect.contains(at))
    });
    if close || outside || pressed(Key::Escape) || !ui.input(|input| input.focused) {
        ui.data_mut(|data| data.remove_temp::<usize>(open_id));
    } else {
        ui.data_mut(|data| data.insert_temp(open_id, current));
    }
    picked.filter(|index| *index != selected)
}

/// The arrow at the right end of a text field. Returns whether it was clicked.
pub fn combo_field(ui: &Ui, salt: impl AsIdSalt, rect: Rect) -> bool {
    let side = Rect::from_min_max(pos2(rect.max.x - 21.0, rect.min.y), rect.max);
    let response = ui.interact(side, ui.scope_id().with(("arrow", salt)), Sense::click());
    let corner = pos2(side.min.x + 5.0, side.center().y.floor() - 5.0);
    let points = [vec2(1.0, 3.0), vec2(9.0, 3.0), vec2(5.0, 8.0)].map(|offset| corner + offset);
    ui.painter().add(Shape::convex_polygon(points.to_vec(), style().text, egui::Stroke::NONE));
    response.clicked()
}

#[derive(Clone, Copy)]
struct Hover {
    id: Id,
    since: f64,
    at: Pos2,
    hidden: bool,
}

/// Shows a short explanation after the mouse rested on a control for a moment.
pub fn tip(ui: &Ui, response: &Response, text: &str) {
    const DELAY: f64 = 0.7;
    const LONGEST: f64 = 10.0;
    if text.is_empty() || !response.hovered() && !response.contains_pointer() {
        return;
    }
    let slot = Id::unique("tooltip");
    let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) else { return };
    let now = ui.input(|input| input.time);
    let state = ui.data(|data| data.get_temp::<Hover>(slot)).filter(|hover| hover.id == response.id);
    let mut hover = state.unwrap_or(Hover { id: response.id, since: now, at: pointer, hidden: false });
    let rests = now - hover.since >= DELAY && !hover.hidden;
    if !rests && !hover.hidden && hover.at.distance(pointer) > 2.0 {
        // Still moving, wait for a rest.
        hover.since = now;
        hover.at = pointer;
    }
    if ui.input(|input| input.pointer.any_pressed()) || now - hover.since > LONGEST {
        hover.hidden = true;
    }
    ui.data_mut(|data| data.insert_temp(slot, hover));
    if hover.hidden {
        return;
    }
    let wait = DELAY - (now - hover.since);
    if wait > 0.0 {
        ui.ctx().request_repaint_after_secs(wait as f32 + 0.01);
        return;
    }
    draw_tip(ui, hover.at, text);
}

fn show_tip(ui: &Ui, text: &str) {
    if let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) {
        draw_tip(ui, pointer, text);
    }
}

fn draw_tip(ui: &Ui, at: Pos2, text: &str) {
    const FONT: Font = Font::regular(12.0);
    let words = shown(text);
    let lines: Vec<&str> = words.lines().collect();
    let widths = lines.iter().map(|line| text::width(ui.painter(), line, FONT));
    let width = verbatim(|| widths.fold(0.0, f32::max)).ceil();
    let size = vec2(width + 14.0, lines.len() as f32 * FONT.line_height() + 10.0);
    let screen = ui.ctx().content_rect();
    let mut corner = at + vec2(2.0, 20.0);
    if corner.x + size.x > screen.max.x {
        corner.x = screen.max.x - size.x;
    }
    if corner.y + size.y > screen.max.y {
        corner.y = at.y - size.y - 4.0;
    }
    let rect = Rect::from_min_size(corner.max(screen.min), size);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("tooltip")));
    let s = style();
    framed(&painter, rect, s.solid_panel, s.line);
    for (index, line) in lines.iter().enumerate() {
        let top = rect.min.y + 5.0 + index as f32 * FONT.line_height();
        text::finished(&painter, area(rect.min.x + 7.0, top, width, 0.0), Align2::LEFT_TOP, line, FONT, s.text);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers};

    use super::*;
    use crate::ui::app::Action;
    use crate::ui::dialogs::Message;
    use crate::ui::headless::{Headless, testing::stage};
    use crate::ui::widgets::{button, slider};

    #[test]
    fn arrow_keys_stay_in_lists_and_sliders() {
        let mut window = Headless::new(vec2(300.0, 300.0), 1.0);
        let (mut choice, mut number) = (0, 0);
        let mut frame = |key: Option<Key>| {
            let modifiers = Modifiers::NONE;
            let event = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            window.run(key.map(event).into_iter().collect(), |ui| {
                let options = ["a", "b", "c", "d"];
                let place = |row: f32| area(10.0, 10.0 + 40.0 * row, 100.0, 30.0);
                choice = combo(ui, "list", place(0.0), &options, choice, FONT, true).unwrap_or(choice);
                slider(ui, "slider", place(1.0), &mut number, 0..=9, 2);
                button("Other").show(ui, place(2.0));
            });
            (choice, number)
        };
        frame(Some(Key::Tab));
        frame(None);
        for wanted in 1..=3 {
            assert_eq!(frame(Some(Key::ArrowDown)).0, wanted);
            frame(None);
        }
        frame(Some(Key::Tab));
        frame(None);
        for wanted in [2, 4, 6] {
            assert_eq!(frame(Some(Key::ArrowUp)), (3, wanted));
            frame(None);
        }
        assert_eq!(frame(Some(Key::ArrowLeft)), (3, 4));
    }

    #[test]
    fn a_list_without_a_choice_starts_at_its_ends() {
        for (keys, wanted) in [
            (&[Key::ArrowDown][..], 0),
            (&[Key::ArrowUp], 2),
            (&[Key::Enter, Key::ArrowDown, Key::Enter], 0),
            (&[Key::Enter, Key::ArrowUp, Key::Enter], 2),
        ] {
            let mut window = Headless::new(vec2(300.0, 300.0), 1.0);
            let mut choice = None;
            for key in [&[Key::Tab], keys].concat() {
                for pressed in [true, false] {
                    let modifiers = Modifiers::NONE;
                    let event = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                    window.run(vec![event], |ui| {
                        let place = area(10.0, 10.0, 100.0, 30.0);
                        choice = choice.or(combo(ui, "list", place, &["a", "b", "c"], usize::MAX, FONT, true));
                    });
                }
            }
            assert_eq!(choice, Some(wanted), "{keys:?}");
        }
    }

    #[test]
    fn keys_only_reach_the_open_menu() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        // The enter key closes this dialog, but not while its menu is open.
        stage.app.core.open(Message::information("Dialog", "Text"));
        stage.settle();
        let dialog = stage.dialog();
        let mut menu: Menu<Action> = Menu::default();
        menu.add("Entry", Box::new(|app| app.core.show_info("Picked", "Text")));
        stage.app.core.open_menu(pos2(5.0, 5.0), menu);
        for key in [Key::ArrowDown, Key::Enter] {
            for pressed in [true, false] {
                let modifiers = Modifiers::NONE;
                stage.frame(dialog, &[Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
        }
        assert_eq!(stage.titles(), ["Dialog", "Picked"]);
    }
}
