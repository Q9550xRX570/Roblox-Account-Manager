//! Accounts that join their game again when they lose the connection.

use egui::{Align2, Rect, Ui, pos2};

use crate::features::auto_rejoin::{Config, State};
use crate::ui::account_row::{AccountRow, ROW, SMALL};
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::heading;
use crate::ui::pages::modern::{self, ACCOUNT, AccountCard, FromRight, several};
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{ListBox, Menu, SCROLL_BAR, Selection, area, button, list_frame};

#[derive(Default)]
pub struct AutoRejoinPage {
    selected: Option<String>,
    rows: Selection,
}

fn destination(config: &Config) -> String {
    if config.join_user { format!("User: {}", config.target_user) } else { format!("Place: {}", config.place_id) }
}

impl AutoRejoinPage {
    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        if s.modern {
            return self.cards(core, ui, rect);
        }
        let (left, right) = (rect.min.x + 10.0, rect.max.x - 10.0);
        let title = area(left, rect.min.y + 10.0, right - left, 17.0);
        heading(ui, title, "Auto-Rejoin");
        let hint = "Right-click for actions";
        text::label(ui.painter(), title, Align2::RIGHT_CENTER, hint, Font::regular(9.0), s.muted);

        let bottom = rect.max.y - 10.0;
        self.list(core, ui, Rect::from_min_max(pos2(left, rect.min.y + 35.0), pos2(right, bottom - 40.0)));

        let (start, stop) = (button("Start All"), button("Stop All"));
        let (start_width, stop_width) = (start.width(ui.painter()), stop.width(ui.painter()));
        let top = bottom - 32.0;
        let stop_left = right - stop_width;
        let start_left = stop_left - 6.0 - start_width;
        if button("Add Account").show(ui, area(left, top, start_left - 6.0 - left, 32.0)).clicked() {
            core.act(App::ask_for_rejoin_accounts);
        }
        if start.show(ui, area(start_left, top, start_width, 32.0)).clicked() {
            core.auto_rejoin.start_all();
        }
        if stop.show(ui, area(stop_left, top, stop_width, 32.0)).clicked() {
            core.auto_rejoin.stop_all();
        }
    }

    fn cards(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let body = modern::about(ui, rect, "Accounts join their game again when they lose the connection.");
        let mut row = FromRight::new(body.with_max_y(body.min.y + 32.0));
        let mut action = |name, icon, tip| {
            let button = button(name).icon(icon).font(Font::regular(12.0)).padding(10.0).tip(tip);
            let place = row.place(button.width(ui.painter()));
            button.show(ui, place).clicked()
        };
        if action("Add Account", Icon::Plus, "Choose accounts and the game they stay in") {
            core.act(App::ask_for_rejoin_accounts);
        }
        if action("Stop All", Icon::Stop, "") {
            core.auto_rejoin.stop_all();
        }
        if action("Start All", Icon::Play, "") {
            core.auto_rejoin.start_all();
        }
        let configs = core.auto_rejoin.configs();
        let running = |name: &str| core.auto_rejoin.status(name).state != State::Inactive;
        let count = configs.iter().filter(|(name, _)| running(name)).count();
        let summary = format!("{}, {count} running", several(configs.len(), "account"));
        let font = Font::semibold(12.0);
        let elide = text::Elide::Right;
        text::elided(ui.painter(), row.rest(), Align2::LEFT_CENTER, &summary, font, style().text, elide);
        self.list(core, ui, modern::with_scroll_bar(body.with_min_y(body.min.y + 46.0)));
    }

    fn list(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let modern = style().modern;
        let inner = if modern { rect } else { list_frame(ui, rect) };
        let configs = core.auto_rejoin.configs();
        if configs.is_empty() {
            self.selected = None;
            if modern {
                let words = "Press Add Account to choose who joins again on their own.";
                return modern::empty(ui, inner, Icon::Refresh, "No accounts yet", words);
            }
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            let message = "No accounts monitored, Press Add Account.";
            text::label(ui.painter(), line, Align2::LEFT_CENTER, message, SMALL, style().muted);
            return;
        }
        // Accounts can come and go, the selection stays at the same one.
        let row = configs.iter().position(|(name, _)| self.selected.as_ref() == Some(name)).unwrap_or(0);
        if self.rows.one() != Some(row) {
            self.rows.select(row);
        }
        let height = if modern { ACCOUNT } else { ROW };
        let list = ListBox { height, count: configs.len(), selection: &mut self.rows };
        let mut action: Option<Action> = None;
        let clicks = list.show(ui, "rejoin", inner, |ui, index, rect, selected| {
            let (name, config) = &configs[index];
            let user_id = core.store.get(name).map(|account| account.user_id).unwrap_or_default();
            let status = core.auto_rejoin.status(name);
            let s = style();
            let (label, color) = match status.state {
                State::Inactive => ("inactive", s.error),
                State::Active => ("active", s.success),
                State::Waiting => ("waiting", s.note),
                State::Launching => ("launching", s.note),
            };
            if modern {
                let card = AccountCard::new(core, ui, rect.with_max_x(inner.max.x - SCROLL_BAR), &user_id, selected);
                let account = name.clone();
                if card.button(ui, Icon::Trash, ("remove", name), true, "Remove") {
                    action = Some(Box::new(move |app| app.ask_to_remove_rejoin(account)));
                } else if card.button(ui, Icon::Pencil, ("edit", name), true, "Edit") {
                    action = Some(Box::new(move |app| app.ask_to_change_rejoin(&account)));
                } else if status.state == State::Inactive {
                    if card.button(ui, Icon::Play, ("start", name), true, "Start") {
                        core.auto_rejoin.start(&account);
                    }
                } else if card.button(ui, Icon::Stop, ("stop", name), true, "Stop") {
                    core.auto_rejoin.stop(&account);
                }
                card.state(ui, label, color, name, &status.detail);
                card.names(name, &destination(config), s.muted);
                return;
            }
            let row = AccountRow::new(core, ui, rect, &user_id, selected, false);
            row.name(name);
            row.line(6.0);
            let place = row.put(label, Font::regular(10.0), color, 6.0);
            row.explain(ui, place, name, &status.detail);
            let target = destination(config);
            let place = row.end(&target, Font::regular(10.0), row.style.muted);
            row.explain(ui, place, name, &target);
        });
        self.selected = self.rows.one().map(|row| configs[row].0.clone());
        if let Some(action) = action {
            core.act(action);
        }
        if let Some((row, at)) = clicks.menu {
            let name = configs[row].0.clone();
            let running = core.auto_rejoin.status(&name).state != State::Inactive;
            let mut menu: Menu<Action> = Menu::default();
            let account = name.clone();
            if running {
                menu.add("Stop", Box::new(move |app: &mut App| app.core.auto_rejoin.stop(&account)));
            } else {
                menu.add("Start", Box::new(move |app: &mut App| app.core.auto_rejoin.start(&account)));
            }
            let account = name.clone();
            menu.add("Edit", Box::new(move |app: &mut App| app.ask_to_change_rejoin(&account)));
            menu.line();
            menu.add("Remove", Box::new(move |app: &mut App| app.ask_to_remove_rejoin(name)));
            core.open_menu(at, menu);
        }
    }
}
