//! All open Roblox clients, to close them or to join their game again.

use std::time::{Duration, Instant, SystemTime};

use egui::{Align2, Rect, Ui, pos2};

use super::heading;
use super::modern::{self, ACCOUNT, AccountCard, FromRight};
use crate::core::language::shown;
use crate::features::auto_rejoin::State;
use crate::features::client_list::Client;
use crate::platform::process::Identity;
use crate::ui::account_row::{AccountRow, ROW, SMALL};
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{ListBox, Menu, SCROLL_BAR, Selection, area, button, list_frame};

/// Only while the page can be seen.
const PAUSE: Duration = Duration::from_secs(5);

pub struct ClientsPage {
    clients: Vec<Client>,
    selection: Selection,
    looked_at: Option<Instant>,
    looking: bool,
}

impl Default for ClientsPage {
    fn default() -> Self {
        Self { clients: Vec::new(), selection: Selection::several(), looked_at: None, looking: false }
    }
}

/// The game, how long it is open and what it uses.
fn describe(core: &Core, client: &Client) -> String {
    let time = client.open_for(SystemTime::now());
    let time = shown(&time);
    let game = core.game_of(&client.username, client.identity).map(|game| format!("{game}, ")).unwrap_or_default();
    let ping = client.ping.map(|ping| format!(", ping {ping} ms")).unwrap_or_default();
    let graphics = client.graphics_mb.map(|memory| format!(", VRAM {memory:.0} MB")).unwrap_or_default();
    format!("{game}{time}, {:.0} MB, {:.1}%{graphics}{ping}", client.memory_mb, client.cpu_percent)
}

/// How many clients are open and what all of them use.
fn summary(clients: &[Client]) -> String {
    let memory: f64 = clients.iter().map(|client| client.memory_mb).sum();
    let mut text = format!("{} open, {memory:.0} MB together", clients.len());
    let graphics: Vec<f64> = clients.iter().filter_map(|client| client.graphics_mb).collect();
    if !graphics.is_empty() {
        text += &format!(", VRAM {:.0} MB", graphics.iter().sum::<f64>());
    }
    text
}

impl ClientsPage {
    pub fn set(&mut self, clients: Vec<Client>) {
        let chosen = self.chosen();
        self.selection.set((0..clients.len()).filter(|row| chosen.contains(&clients[*row].identity)));
        self.clients = clients;
        self.looked_at = Some(Instant::now());
        self.looking = false;
    }

    /// Looks again soon, after a client was closed.
    pub fn look_again(&mut self) {
        self.looked_at = None;
    }

    fn chosen(&self) -> Vec<Identity> {
        self.selection.rows().filter_map(|row| Some(self.clients.get(row)?.identity)).collect()
    }

    fn update(&mut self, core: &Core, ui: &Ui) {
        let is_old = self.looked_at.is_none_or(|at| at.elapsed() >= PAUSE);
        if is_old && !self.looking {
            self.looking = true;
            let list = core.client_list.clone();
            core.tasks.run("clients", move || list.look(), |app, clients| app.pages.clients.set(clients));
        }
        ui.ctx().request_repaint_after(PAUSE);
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        self.update(core, ui);
        let s = style();
        let summary = summary(&self.clients);
        let close_all = button("Close All").enabled(!self.clients.is_empty());
        let clicked;
        if s.modern {
            let body = modern::about(ui, rect, "Every open Roblox client, also the ones started somewhere else.");
            let mut row = FromRight::new(body.with_max_y(body.min.y + 32.0));
            let close_all = close_all.icon(Icon::Close).font(Font::regular(12.0)).padding(10.0);
            let place = row.place(close_all.width(ui.painter()));
            clicked = close_all.show(ui, place).clicked();
            let font = Font::semibold(12.0);
            let elide = text::Elide::Right;
            text::elided(ui.painter(), row.rest(), Align2::LEFT_CENTER, &summary, font, s.text, elide);
            self.list(core, ui, modern::with_scroll_bar(body.with_min_y(body.min.y + 46.0)));
        } else {
            let (left, right) = (rect.min.x + 10.0, rect.max.x - 10.0);
            let title = area(left, rect.min.y + 10.0, right - left, 17.0);
            heading(ui, title, "Clients");
            let hint = "Right-click for actions";
            text::label(ui.painter(), title, Align2::RIGHT_CENTER, hint, Font::regular(9.0), s.muted);
            let bottom = rect.max.y - 10.0;
            self.list(core, ui, Rect::from_min_max(pos2(left, rect.min.y + 35.0), pos2(right, bottom - 40.0)));
            let width = close_all.width(ui.painter());
            let foot = area(left, bottom - 32.0, right - left, 32.0);
            text::label(ui.painter(), foot, Align2::LEFT_CENTER, &summary, SMALL, s.muted);
            clicked = close_all.show(ui, foot.with_min_x(right - width)).clicked();
        }
        if clicked {
            let all = self.clients.clone();
            core.act(move |app| app.ask_to_close_clients(all));
        }
    }

    fn list(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let modern = style().modern;
        let inner = if modern { rect } else { list_frame(ui, rect) };
        if self.clients.is_empty() {
            if modern {
                return modern::empty(ui, inner, Icon::Game, "No open clients", "Accounts that play appear here.");
            }
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            text::label(ui.painter(), line, Align2::LEFT_CENTER, "No open clients.", SMALL, style().muted);
            return;
        }
        let mut action: Option<Action> = None;
        let clients = &self.clients;
        let height = if modern { ACCOUNT } else { ROW };
        let list = ListBox { height, count: clients.len(), selection: &mut self.selection };
        let clicks = list.show(ui, "clients", inner, |ui, index, rect, selected| {
            let client = &clients[index];
            let (s, line) = (style(), describe(core, client));
            let name = client.name();
            // Nobody has given this name.
            let name = if client.username.is_empty() { shown(&name) } else { name.as_str().into() };
            let salt = (client.identity.pid, client.identity.created);
            let status = core.auto_rejoin.status(&client.username);
            let rejoins = status.state != State::Inactive;
            let about = match core.auto_rejoin.last_rejoin(&client.username) {
                Some(time) => format!("{}\nLast rejoin at {time}, the connection was lost.", status.detail),
                None => status.detail.clone(),
            };
            if modern {
                let place = rect.with_max_x(inner.max.x - SCROLL_BAR);
                let card = AccountCard::new(core, ui, place, &client.user_id, selected);
                if card.button(ui, Icon::Close, ("close", salt), true, "Close") {
                    let client = client.clone();
                    action = Some(Box::new(move |app| app.ask_to_close_clients(vec![client])));
                }
                let can_join = !client.username.is_empty();
                if card.button(ui, Icon::Refresh, ("rejoin", salt), can_join, "Close and join the same game again") {
                    let client = client.clone();
                    action = Some(Box::new(move |app| app.ask_to_rejoin(client)));
                }
                if rejoins {
                    card.state(ui, "Auto-Rejoin", s.success, salt, &about);
                }
                card.names(&name, &line, s.muted);
                return;
            }
            let row = AccountRow::new(core, ui, rect, &client.user_id, selected, false);
            row.name(&name);
            if rejoins {
                row.line(6.0);
                let place = row.put("Auto-Rejoin", Font::regular(10.0), s.success, 6.0);
                row.explain(ui, place, &format!("{salt:?}"), &about);
            }
            row.end(&line, Font::regular(10.0), s.muted);
        });
        if let Some(action) = action {
            core.act(action);
        }
        let Some((_, at)) = clicks.menu else { return };
        let chosen: Vec<Client> = self.selection.rows().map(|row| self.clients[row].clone()).collect();
        let mut menu: Menu<Action> = Menu::default();
        if let [client] = chosen.as_slice() {
            let client = client.clone();
            let can_join = !client.username.is_empty();
            menu.add("Rejoin", Box::new(move |app: &mut App| app.ask_to_rejoin(client))).enabled(can_join);
        }
        menu.add("Close", Box::new(move |app: &mut App| app.ask_to_close_clients(chosen)));
        core.open_menu(at, menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_adds_up_what_is_known() {
        let client = |graphics_mb| Client {
            identity: Identity { pid: 1, created: 1 },
            user_id: String::new(),
            username: String::new(),
            memory_mb: 500.0,
            cpu_percent: 0.0,
            graphics_mb,
            ping: None,
        };
        assert_eq!(summary(&[client(None), client(None)]), "2 open, 1000 MB together");
        let some = [client(Some(600.0)), client(None), client(Some(250.0))];
        assert_eq!(summary(&some), "3 open, 1500 MB together, VRAM 850 MB");
    }
}
