//! The friends of an account, to join one of them.

use egui::{Align2, Color32, Rect, Ui, Vec2, pos2, vec2};

use super::{ButtonRow, Dialog, dialog_button, modern};
use crate::core::Outcome;
use crate::features::friends::{self, Doing, Friend};
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::form::font;
use crate::ui::pages::modern::{FromRight, SMALL, card, empty, with_scroll_bar};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Field, ListBox, Look, Selection, area, list_frame};

pub struct Friends {
    account: String,
    friends: Vec<Friend>,
    /// The friends that match the search.
    shown: Vec<usize>,
    selection: Selection,
    search: String,
    status: String,
    loading: bool,
    /// Results of an older request are ignored.
    turn: u64,
    opened: bool,
}

fn tell(app: &mut App, turn: u64, result: Outcome<Vec<Friend>>) {
    let Some((id, mut dialog)) = app.core.dialogs.take_out::<Friends>() else { return };
    if dialog.turn == turn {
        dialog.receive(&mut app.core, result);
    }
    app.core.dialogs.put_in(id, dialog);
}

impl Friends {
    pub fn new(core: &Core, account: &str) -> Self {
        let mut dialog = Self::with(account, Vec::new());
        dialog.load(core);
        dialog
    }

    /// A window that shows these friends, for pictures and tests.
    pub fn with(account: &str, friends: Vec<Friend>) -> Self {
        // Another window can still wait for an answer.
        static TURNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let turn = TURNS.fetch_add(1 << 20, std::sync::atomic::Ordering::Relaxed);
        let mut dialog = Self {
            account: account.to_owned(),
            friends,
            shown: Vec::new(),
            selection: Selection::single(),
            search: String::new(),
            status: String::new(),
            loading: false,
            turn,
            opened: false,
        };
        dialog.find();
        dialog
    }

    fn load(&mut self, core: &Core) {
        self.turn += 1;
        self.loading = true;
        self.status = "Loading friends...".into();
        let account = core.store.get(&self.account).unwrap_or_default();
        let turn = self.turn;
        core.tasks.run("friends", move || friends::load(&account), move |app, result| tell(app, turn, result));
    }

    fn receive(&mut self, core: &mut Core, result: Outcome<Vec<Friend>>) {
        self.loading = false;
        match result {
            Ok(friends) => {
                self.friends = friends;
                self.find();
            }
            Err(failure) => {
                self.status = "Could not load the friends.".into();
                core.show_failure(&failure);
            }
        }
    }

    /// Applies the search.
    fn find(&mut self) {
        let matching = self.friends.iter().enumerate().filter(|(_, friend)| friend.matches(&self.search));
        self.shown = matching.map(|(index, _)| index).collect();
        self.selection.clear();
        let playing = self.friends.iter().filter(|friend| friend.doing <= Doing::Hidden).count();
        self.status = format!("{} friend(s), {playing} in a game.", self.friends.len());
    }

    fn chosen(&self) -> Option<&Friend> {
        self.friends.get(*self.shown.get(self.selection.one()?)?)
    }

    fn search_field(&mut self, ui: &mut Ui, rect: Rect) {
        let before = self.search.clone();
        let field = Field::new("search", &mut self.search)
            .placeholder("Search friends or games")
            .clear_button()
            .font(font())
            .focus(!self.opened);
        let field = if style().modern { field.pill(Icon::Search) } else { field };
        field.show(ui, rect);
        self.opened = true;
        if self.search != before {
            self.find();
        }
    }

    /// Returns whether a friend was clicked twice. One click puts the name in the box of the page.
    fn list(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let s = style();
        let before = self.selection.one();
        let (inner, height) = if s.modern { (with_scroll_bar(rect), 46.0) } else { (list_frame(ui, rect), 26.0) };
        if self.shown.is_empty() {
            let words = match (self.loading, self.friends.is_empty()) {
                (true, true) => "Loading friends...",
                (false, true) => "No friends to show",
                _ => "No friend matches your search",
            };
            if s.modern {
                empty(ui, rect, Icon::Accounts, words, "");
            } else {
                let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
                text::label(ui.painter(), line, Align2::LEFT_CENTER, words, SMALL, s.muted);
            }
            return false;
        }
        let (friends, shown) = (&self.friends, &self.shown);
        let list = ListBox { height, count: shown.len(), selection: &mut self.selection };
        let clicks = list.show(ui, "friends", inner, |ui, index, row, selected| {
            let place = if s.modern { Rect::from_min_max(row.min, pos2(rect.max.x, row.max.y - 6.0)) } else { row };
            if s.modern {
                ui.painter().add(card(place, selected, ui.rect_contains_pointer(place)));
            } else if selected {
                ui.painter().rect_filled(place, 0.0, s.select);
            }
            paint_friend(ui, place, &friends[shown[index]]);
        });
        if self.selection.one() != before
            && let Some(name) = self.chosen().map(|friend| friend.name.clone())
        {
            core.act(move |app| app.pages.accounts.user = name);
        }
        clicks.double.is_some()
    }

    /// Joins the chosen friend and closes the window.
    fn join(&self, core: &mut Core) -> bool {
        let Some(name) = self.chosen().map(|friend| friend.name.clone()) else { return true };
        core.act(move |app| {
            app.pages.accounts.user = name;
            app.join_user();
        });
        false
    }
}

fn paint_friend(ui: &Ui, rect: Rect, friend: &Friend) {
    let s = style();
    let color: Color32 = match friend.doing {
        Doing::Playing => s.success,
        Doing::Hidden => s.warning,
        Doing::Online => s.accent,
        Doing::Offline => s.muted,
    };
    ui.painter().circle_filled(pos2(rect.min.x + 16.0, rect.center().y), 4.0, color);
    let room = Rect::from_min_max(pos2(rect.min.x + 30.0, rect.min.y), pos2(rect.max.x - 12.0, rect.max.y));
    let label = if friend.display_name.is_empty() || friend.display_name == friend.name {
        friend.name.clone()
    } else {
        format!("{} (@{})", friend.display_name, friend.name)
    };
    let (name, words) = if friend.doing == Doing::Playing { (s.text, s.text) } else { (s.muted, s.muted) };
    let left = room.with_max_x(room.min.x + (room.width() * 0.55).floor());
    let font = Font::semibold(12.0);
    let shown = text::verbatim(|| {
        text::elided(ui.painter(), left, Align2::LEFT_CENTER, &label, font, name, Elide::Right)
    });
    let rest = room.with_min_x(shown.max.x + 12.0);
    text::elided(ui.painter(), rest, Align2::RIGHT_CENTER, &friend.describe(), SMALL, words, Elide::Right);
}

impl Dialog for Friends {
    fn title(&self) -> String {
        format!("Friends of {}", self.account)
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        if style().modern { vec2(560.0, 500.0) } else { vec2(500.0, 420.0) }
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(420.0, 320.0))
    }

    fn modal(&self) -> bool {
        false
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let modern = style().modern;
        let window = ui.max_rect();
        let body = if modern {
            modern::body(ui)
        } else {
            Rect::from_min_max(window.min + vec2(16.0, 14.0), window.max - vec2(16.0, 60.0))
        };
        let mut row = FromRight::new(body.with_max_y(body.min.y + 34.0));
        let refresh = dialog_button("Refresh").icon(Icon::Refresh).enabled(!self.loading);
        let refresh = if modern { refresh.look(Look::Clear) } else { refresh };
        if refresh.show(ui, row.place(94.0)).clicked() {
            self.load(core);
        }
        self.search_field(ui, row.rest());
        let line = area(body.min.x, body.min.y + 42.0, body.width(), 16.0);
        text::label(ui.painter(), line, Align2::LEFT_CENTER, &self.status, SMALL, style().muted);
        if self.list(core, ui, body.with_min_y(body.min.y + 66.0)) {
            return self.join(core);
        }
        let disabled: &[usize] = if self.chosen().is_some() { &[] } else { &[0] };
        let buttons = ButtonRow::wide(&["Join", "Close"]).default(None).disabled(disabled);
        match buttons.show(ui, window.max.x - 16.0, window.max.y - 46.0) {
            Some(0) => self.join(core),
            Some(_) => false,
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::headless::testing;
    use crate::ui::style::Interface;

    #[test]
    fn a_friend_is_put_in_the_box_with_one_click() {
        for (interface, first) in [(Interface::Classic, 96.0), (Interface::Modern, 144.0)] {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = testing::stage(folder.path());
            stage.app.set_interface(interface);
            let friend = |name: &str, doing| Friend {
                name: name.into(),
                display_name: String::new(),
                doing,
                game: String::new(),
            };
            let friends = vec![friend("Plays", Doing::Playing), friend("Sleeps", Doing::Offline)];
            stage.app.core.open(Friends::with("A", friends));
            stage.settle();
            let dialog = stage.dialog();
            stage.press(dialog, (200.0, first), egui::PointerButton::Primary);
            stage.settle();
            assert_eq!(stage.app.pages.accounts.user, "Plays", "{interface:?}");
            assert_eq!(stage.titles(), ["Friends of A"], "one click does not join");
        }
    }
}
