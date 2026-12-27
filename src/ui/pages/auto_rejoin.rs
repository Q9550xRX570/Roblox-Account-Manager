//! Accounts that join their game again when they lose the connection.

use egui::{Align2, Rect, Ui, pos2};

use crate::features::auto_rejoin::{Config, State};
use crate::ui::account_row::{AccountRow, ROW, SMALL};
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{ListBox, Menu, Selection, area, button, list_frame};

#[derive(Default)]
pub struct AutoRejoinPage {
    selected: Option<String>,
    rows: Selection,
}

fn destination(config: &Config) -> String {
    if config.join_user {
        format!("User: {}", config.target_user)
    } else {
        format!("Place: {}", config.place_id)
    }
}

impl AutoRejoinPage {
    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (left, right) = (rect.min.x + 10.0, rect.max.x - 10.0);
        let title = area(left, rect.min.y + 10.0, right - left, 17.0);
        text::label(
            ui.painter(),
            title,
            Align2::LEFT_CENTER,
            "Auto-Rejoin",
            Font::bold(13.0),
            s.text,
        );
        let hint = "Right-click for actions";
        text::label(
            ui.painter(),
            title,
            Align2::RIGHT_CENTER,
            hint,
            Font::regular(9.0),
            s.muted,
        );

        let bottom = rect.max.y - 10.0;
        self.list(
            core,
            ui,
            Rect::from_min_max(pos2(left, rect.min.y + 35.0), pos2(right, bottom - 40.0)),
        );

        let (start, stop) = (button("Start All"), button("Stop All"));
        let (start_width, stop_width) = (start.width(ui.painter()), stop.width(ui.painter()));
        let top = bottom - 32.0;
        let stop_left = right - stop_width;
        let start_left = stop_left - 6.0 - start_width;
        if button("Add Account")
            .show(ui, area(left, top, start_left - 6.0 - left, 32.0))
            .clicked()
        {
            core.act(App::ask_for_rejoin_accounts);
        }
        if start
            .show(ui, area(start_left, top, start_width, 32.0))
            .clicked()
        {
            core.auto_rejoin.start_all();
        }
        if stop
            .show(ui, area(stop_left, top, stop_width, 32.0))
            .clicked()
        {
            core.auto_rejoin.stop_all();
        }
    }

    fn list(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let inner = list_frame(ui, rect);
        let configs = core.auto_rejoin.configs();
        if configs.is_empty() {
            self.selected = None;
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            let message = "No accounts monitored, Press Add Account.";
            text::label(
                ui.painter(),
                line,
                Align2::LEFT_CENTER,
                message,
                SMALL,
                style().muted,
            );
            return;
        }
        // Accounts can come and go, the selection stays at the same one.
        let row = configs
            .iter()
            .position(|(name, _)| self.selected.as_ref() == Some(name))
            .unwrap_or(0);
        if self.rows.one() != Some(row) {
            self.rows.select(row);
        }
        let list = ListBox {
            height: ROW,
            count: configs.len(),
            selection: &mut self.rows,
        };
        let clicks = list.show(ui, "rejoin", inner, |ui, index, rect, selected| {
            let (name, config) = &configs[index];
            let user_id = core
                .store
                .get(name)
                .map(|account| account.user_id)
                .unwrap_or_default();
            let row = AccountRow::new(core, ui, rect, &user_id, selected, false);
            row.name(name);
            row.line(6.0);
            let status = core.auto_rejoin.status(name);
            let (label, color) = match status.state {
                State::Inactive => ("inactive", row.style.error),
                State::Active => ("active", row.style.success),
                State::Waiting => ("waiting", row.style.note),
                State::Launching => ("launching", row.style.note),
            };
            let place = row.put(label, Font::regular(10.0), color, 6.0);
            row.explain(ui, place, name, &status.detail);
            let target = destination(config);
            let place = row.end(&target, Font::regular(10.0), row.style.muted);
            row.explain(ui, place, name, &target);
        });
        self.selected = self.rows.one().map(|row| configs[row].0.clone());
        if let Some((row, at)) = clicks.menu {
            let name = configs[row].0.clone();
            let running = core.auto_rejoin.status(&name).state != State::Inactive;
            let mut menu: Menu<Action> = Menu::default();
            let account = name.clone();
            if running {
                menu.add(
                    "Stop",
                    Box::new(move |app: &mut App| app.core.auto_rejoin.stop(&account)),
                );
            } else {
                menu.add(
                    "Start",
                    Box::new(move |app: &mut App| app.core.auto_rejoin.start(&account)),
                );
            }
            let account = name.clone();
            menu.add(
                "Edit",
                Box::new(move |app: &mut App| app.ask_to_change_rejoin(&account)),
            );
            menu.line();
            menu.add(
                "Remove",
                Box::new(move |app: &mut App| app.ask_to_remove_rejoin(name)),
            );
            core.open_menu(at, menu);
        }
    }
}
