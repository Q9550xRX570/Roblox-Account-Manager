//! Hides and shows the windows of Roblox clients.

use std::collections::HashSet;

use egui::{Align2, Rect, Ui};

use crate::core::language;
use crate::features::headless;
use crate::ui::account_row::{AccountRow, ROW, SMALL};
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::form::{self, Form};
use crate::ui::pages::heading;
use crate::ui::pages::modern::{self, ACCOUNT, AccountCard, FromRight};
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{
    FIELD_FONT, ListBox, Menu, NumberField, SCROLL_BAR, Selection, area, button, check_box, list_frame, switch, tip,
};

const INTERVAL_TIP: &str = "How often the Headless Manager looks for new Roblox windows.\n\
    A longer interval uses less CPU but notices new clients later.";
const ENABLE_TIP: &str = "Scan for running Roblox clients so their windows can be hidden or shown.\n\
    Turning it off shows every hidden window again.";
const ADD_TIP: &str = "Choose saved accounts whose windows are hidden every time they open";
const ABOUT: &str = "Hide Roblox windows while the clients keep running. \
    Auto Hide accounts are hidden every time they open, even after Auto-Rejoin.";

/// A client, or an account that is hidden on its own but does not run.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    pid: Option<u32>,
    username: String,
    user_id: String,
    hidden: bool,
}

impl Row {
    fn is_same(&self, other: &Self) -> bool {
        self.pid == other.pid && (self.pid.is_some() || self.username == other.username)
    }
}

pub struct HeadlessPage {
    rows: Vec<Row>,
    selection: Selection,
}

impl Default for HeadlessPage {
    fn default() -> Self {
        Self { rows: Vec::new(), selection: Selection::several() }
    }
}

/// Saved accounts first, in their order.
fn rows(core: &Core, auto_hide: &[String]) -> Vec<Row> {
    let mut clients = core.headless.clients();
    let mut names: Vec<(String, String)> = Vec::new();
    let mut known = HashSet::new();
    let hidden: HashSet<String> = auto_hide.iter().map(|name| name.to_lowercase()).collect();
    for account in core.store.accounts() {
        let name = account.username.to_lowercase();
        if hidden.contains(&name) || clients.iter().any(|client| client.username.to_lowercase() == name) {
            known.insert(name);
            names.push((account.username, account.user_id));
        }
    }
    let mut others: Vec<&String> = auto_hide.iter().filter(|name| !known.contains(&name.to_lowercase())).collect();
    others.sort_by_key(|name| name.to_lowercase());
    names.extend(others.into_iter().map(|name| (name.clone(), String::new())));

    let mut rows = Vec::new();
    for (username, user_id) in names {
        let (own, rest): (Vec<_>, Vec<_>) =
            clients.into_iter().partition(|client| client.username.to_lowercase() == username.to_lowercase());
        clients = rest;
        if own.is_empty() {
            rows.push(Row { pid: None, username: username.clone(), user_id, hidden: false });
        }
        rows.extend(own.into_iter().map(|client| Row {
            pid: Some(client.identity.pid),
            username: username.clone(),
            user_id: client.user_id,
            hidden: client.hidden,
        }));
    }
    rows.extend(clients.into_iter().map(|client| Row {
        pid: Some(client.identity.pid),
        username: client.username,
        user_id: client.user_id,
        hidden: client.hidden,
    }));
    rows
}

impl HeadlessPage {
    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        if s.modern {
            return self.cards(core, ui, rect);
        }
        let (left, right) = (rect.min.x + 10.0, rect.max.x - 10.0);
        let line = |top: f32, height: f32| area(left, rect.min.y + top, right - left, height);
        let title = line(10.0, 17.0);
        heading(ui, title, "Headless Manager");
        let hint = "Right-click for actions";
        text::label(ui.painter(), title, Align2::RIGHT_CENTER, hint, Font::regular(9.0), s.muted);
        let lines = text::wrap(ui.ctx(), ABOUT, SMALL, right - left);
        for (index, words) in lines.iter().enumerate() {
            let place = line(35.0 + index as f32 * 15.0, 15.0);
            text::label(ui.painter(), place, Align2::LEFT_CENTER, words, SMALL, s.muted);
        }
        let top = 43.0 + lines.len() as f32 * 15.0;
        let mut on = core.settings.flag("headless_manager_enabled", false);
        if check_box(ui, line(top, 15.0), "Enable Headless Manager", &mut on, true, ENABLE_TIP) {
            core.act(move |app| app.set_headless_manager(on));
        }

        let bottom = rect.max.y - rect.min.y - 10.0;
        self.list(core, ui, line(top + 23.0, bottom - 40.0 - top - 23.0));

        let foot = line(bottom - 32.0, 32.0);
        let field = area(right - 80.0, foot.min.y + 2.0, 80.0, 28.0);
        let font = FIELD_FONT;
        let width = text::width(ui.painter(), "Scan Interval", font).ceil();
        let label = area(field.min.x - 6.0 - width, foot.min.y, width, 32.0);
        text::label(ui.painter(), label, Align2::LEFT_CENTER, "Scan Interval", font, s.text);
        let response = ui.interact(label, ui.scope_id().with("interval"), egui::Sense::hover());
        tip(ui, &response, INTERVAL_TIP);
        Self::interval(core, ui, field, FIELD_FONT);
        let add = button("Add Auto Hide Account").tip(ADD_TIP);
        if add.show(ui, area(left, foot.min.y, label.min.x - 16.0 - left, 32.0)).clicked() {
            core.act(App::ask_for_auto_hide);
        }
    }

    fn interval(core: &Core, ui: &mut Ui, rect: Rect, font: Font) {
        let mut seconds = headless::scan_pause(&core.settings).round();
        let number = NumberField::new("seconds", 3.0..=60.0).suffix(" s").font(font).tip(INTERVAL_TIP);
        if number.show(ui, rect, &mut seconds) {
            core.save_setting("headless_scan_interval_seconds", seconds as i64);
        }
    }

    /// The modern interface.
    fn cards(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let add = button("Add Account").icon(Icon::Plus).font(Font::regular(12.0)).padding(10.0).tip(ADD_TIP);
        let place = FromRight::head(ui, rect).place(add.width(ui.painter()));
        if add.show(ui, place).clicked() {
            core.act(App::ask_for_auto_hide);
        }
        let body = modern::about(ui, rect, ABOUT);
        let mut form = Form::new(core, ui, body.min, body.width());
        form.section("");
        let on = form.core.settings.flag("headless_manager_enabled", false);
        let row = form.row(28.0);
        let mut new = on;
        if switch(form.ui, row, "Enable Headless Manager", &mut new, true, ENABLE_TIP) {
            form.core.act(move |app| app.set_headless_manager(new));
        }
        form.section("");
        let place = form.value_row("Scan Interval", INTERVAL_TIP, 80.0, 0.0);
        Self::interval(form.core, form.ui, place, form::font());
        let top = body.min.y + form.finish() + 14.0;
        self.list(core, ui, modern::with_scroll_bar(body.with_min_y(top)));
    }

    /// Takes over new rows without losing the selection.
    fn update(&mut self, rows: Vec<Row>) {
        if rows == self.rows {
            return;
        }
        let selected: Vec<Row> = self.selection.rows().map(|row| self.rows[row].clone()).collect();
        let is_selected = |row: &Row| selected.iter().any(|old| old.is_same(row));
        self.selection.set((0..rows.len()).filter(|row| is_selected(&rows[*row])));
        self.rows = rows;
    }

    fn list(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let modern = style().modern;
        let inner = if modern { rect } else { list_frame(ui, rect) };
        let auto_hide = headless::auto_hide(&core.settings);
        let on = core.headless.is_on();
        self.update(rows(core, &auto_hide));
        if self.rows.is_empty() {
            if modern {
                let words = if on {
                    "Running clients appear here. Press Add Account to hide one every time it opens."
                } else {
                    "Turn the manager on to see running clients, or press Add Account."
                };
                return modern::empty(ui, inner, Icon::EyeOff, "Nothing to hide", words);
            }
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            let message = if on {
                "No Auto Hide accounts or running clients, press Add Auto Hide Account."
            } else {
                "No Auto Hide accounts, press Add Auto Hide Account."
            };
            text::label(ui.painter(), line, Align2::LEFT_CENTER, message, SMALL, style().muted);
            return;
        }
        let is_automatic = |name: &str| {
            let name = name.to_lowercase();
            auto_hide.iter().any(|known| known.to_lowercase() == name)
        };
        let small = Font::regular(10.0);
        let height = if modern { ACCOUNT } else { ROW };
        let mut action: Option<Action> = None;
        let list = ListBox { height, count: self.rows.len(), selection: &mut self.selection };
        let clicks = list.show(ui, "headless", inner, |ui, index, rect, selected| {
            let entry = &self.rows[index];
            let s = style();
            let (status, color, about) = match entry.pid {
                _ if !on => {
                    let about = "Turn on Enable Headless Manager to hide or show this window.";
                    ("off", s.muted, about.to_owned())
                }
                None => {
                    let about = "No Roblox client was found for this account.";
                    ("not running", s.muted, about.to_owned())
                }
                Some(pid) if entry.hidden => ("hidden", s.success, format!("Window hidden (PID {pid})")),
                Some(pid) => ("shown", s.error, format!("Window shown (PID {pid})")),
            };
            let salt = format!("{}{:?}", entry.username, entry.pid);
            if modern {
                let place = rect.with_max_x(inner.max.x - SCROLL_BAR);
                let card = AccountCard::new(core, ui, place, &entry.user_id, selected);
                let automatic = is_automatic(&entry.username);
                let (icon, hint) = match automatic {
                    true => (Icon::Trash, "Remove from Auto Hide"),
                    false => (Icon::Plus, "Add to Auto Hide"),
                };
                if card.button(ui, icon, ("auto hide", &salt), true, hint) {
                    let name = entry.username.clone();
                    action = Some(Box::new(move |app| app.set_auto_hide(&[name], !automatic)));
                }
                let (icon, hint) = if entry.hidden { (Icon::Eye, "Show") } else { (Icon::EyeOff, "Hide") };
                let pid = entry.pid.filter(|_| on);
                if card.button(ui, icon, ("window", &salt), pid.is_some(), hint)
                    && let Some(pid) = pid
                {
                    core.headless.set_hidden(&[pid], !entry.hidden);
                }
                card.state(ui, status, color, &salt, &about);
                let (line, color) = if automatic { ("Auto Hide", s.note) } else { ("", s.muted) };
                card.names(&entry.username, line, color);
                return;
            }
            let row = AccountRow::new(core, ui, rect, &entry.user_id, selected, false);
            row.name(&entry.username);
            row.line(6.0);
            let place = row.put(status, small, color, 6.0);
            row.explain(ui, place, &salt, &about);
            if is_automatic(&entry.username) {
                let place = row.end("Auto Hide", small, row.style.note);
                row.explain(ui, place, &salt, "This account's window is hidden every time it opens.");
            }
        });
        if let Some(action) = action {
            core.act(action);
        }
        let Some((_, at)) = clicks.menu else { return };
        let chosen: Vec<Row> = self.selection.rows().map(|row| self.rows[row].clone()).collect();
        let pids = |hidden: bool| -> Vec<u32> {
            chosen.iter().filter(|row| row.hidden == hidden).filter_map(|row| row.pid).collect()
        };
        let (shown, hidden) = (pids(false), pids(true));
        let reason = match (on, shown.is_empty() && hidden.is_empty()) {
            (false, _) => " (Headless Manager is off)",
            (true, true) => " (not running)",
            _ => "",
        };
        let mut menu: Menu<Action> = Menu::default();
        for (name, pids, hide) in [("Hide", shown, true), ("Show", hidden, false)] {
            let enabled = on && !pids.is_empty();
            let action: Action = Box::new(move |app| app.core.headless.set_hidden(&pids, hide));
            menu.add(format!("{}{}", language::shown(name), language::shown(reason)), action).enabled(enabled);
        }
        menu.line();
        let mut names: Vec<String> = Vec::new();
        for row in chosen {
            if !names.contains(&row.username) {
                names.push(row.username);
            }
        }
        let automatic = names.iter().all(|name| is_automatic(name));
        let name = if automatic { "Remove from Auto Hide" } else { "Add to Auto Hide" };
        menu.add(name, Box::new(move |app: &mut App| app.set_auto_hide(&names, !automatic)));
        core.open_menu(at, menu);
    }
}
