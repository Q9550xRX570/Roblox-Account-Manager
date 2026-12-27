//! The private servers an account owns.

use egui::{Align2, Key, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::{Dialog, Message, dialog_button};
use crate::core::{Outcome, StopGuard};
use crate::features::private_servers::{self, Server};
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{FIELD_FONT, Field, Rows, area, combo, tip};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Copy,
    Apply,
}

pub struct PrivateServers {
    accounts: Vec<String>,
    account: usize,
    place_id: String,
    servers: Vec<Server>,
    selected: Option<usize>,
    status: String,
    loading: bool,
    /// What a new link is for.
    waiting: Option<Use>,
    /// Results for older inputs are ignored.
    turn: u64,
    work: StopGuard,
    opened: bool,
}

fn tell(app: &mut App, turn: u64, news: impl FnOnce(&mut PrivateServers, &mut Core)) {
    let Some((id, mut dialog)) = app.core.dialogs.take_out::<PrivateServers>() else {
        return;
    };
    if dialog.turn == turn {
        news(&mut dialog, &mut app.core);
    }
    app.core.dialogs.put_in(id, dialog);
}

impl PrivateServers {
    pub fn new(core: &Core, selected: Option<&str>) -> Self {
        let accounts = core.store.names();
        let account = selected.and_then(|name| accounts.iter().position(|account| account == name));
        Self {
            account: account.unwrap_or(0),
            accounts,
            place_id: String::new(),
            servers: Vec::new(),
            selected: None,
            status: String::new(),
            loading: false,
            waiting: None,
            turn: 0,
            work: StopGuard::default(),
            opened: false,
        }
    }

    fn reset(&mut self) {
        self.turn += 1;
        self.work = StopGuard::default();
        self.waiting = None;
        self.servers.clear();
        self.selected = None;
        self.loading = false;
        self.status = "Press Refresh to load servers.".into();
    }

    fn load(&mut self, core: &Core) {
        self.reset();
        let Some(name) = self.accounts.get(self.account) else {
            self.status = "No saved accounts.".into();
            return;
        };
        let account = core.store.get(name).unwrap_or_default();
        self.loading = true;
        self.status = "Loading private servers...".into();
        let (turn, stop, place_id) = (
            self.turn,
            self.work.0.clone(),
            self.place_id.trim().to_owned(),
        );
        let tasks = core.tasks.clone();
        let found = move |server: Server| {
            tasks.post(move |app| {
                tell(app, turn, |dialog, _| {
                    dialog.servers.push(server);
                    dialog.selected.get_or_insert(0);
                    dialog.status =
                        format!("{} private server(s). Loading...", dialog.servers.len());
                });
            });
        };
        core.tasks.run(
            "private servers",
            move || {
                private_servers::load(&account.cookie, &account.user_id, &place_id, &stop, &found)
            },
            move |app, result| tell(app, turn, |dialog, core| dialog.loaded(core, result)),
        );
    }

    fn loaded(&mut self, core: &mut Core, result: Outcome<usize>) {
        self.loading = false;
        match result {
            Ok(0) => self.status = "No owned private servers found.".into(),
            Ok(count) => self.status = format!("{count} private server(s)."),
            Err(failure) => {
                self.status = "Could not load private servers.".into();
                core.show_failure(&failure);
            }
        }
    }

    /// Uses the link of the selected server. Asks when there is none yet.
    fn use_link(&mut self, core: &mut Core, what: Use) -> bool {
        let Some(server) = self.selected.and_then(|index| self.servers.get(index)) else {
            return true;
        };
        if !server.link.is_empty() {
            return self.finish(core, what, &server.clone());
        }
        let turn = self.turn;
        let text = "This server has no join link. Generate a new join code?\n\nThis replaces the server's \
                    current join code on Roblox.";
        core.open(Message::question(
            "Generate Private Server Link",
            text,
            false,
            move |app| {
                tell(app, turn, |dialog, core| dialog.new_link(core, what));
            },
        ));
        true
    }

    fn new_link(&mut self, core: &Core, what: Use) {
        let Some(server) = self
            .selected
            .and_then(|index| self.servers.get(index))
            .cloned()
        else {
            return;
        };
        self.waiting = Some(what);
        self.status = "Generating private server link...".into();
        let account = self
            .accounts
            .get(self.account)
            .and_then(|name| core.store.get(name))
            .unwrap_or_default();
        let (turn, stop, id) = (self.turn, self.work.0.clone(), server.id.clone());
        core.tasks.run(
            "private server link",
            move || private_servers::new_link(&account.cookie, &server.id, &server.place_id, &stop),
            move |app, result| {
                let mut close = false;
                tell(app, turn, |dialog, core| {
                    close = !dialog.link_ready(core, &id, result)
                });
                if close {
                    app.core.dialogs.close::<Self>();
                }
            },
        );
    }

    fn link_ready(&mut self, core: &mut Core, id: &str, result: Outcome<String>) -> bool {
        let Some(what) = self.waiting.take() else {
            return true;
        };
        match result {
            Ok(link) => {
                let Some(server) = self.servers.iter_mut().find(|server| server.id == id) else {
                    return true;
                };
                server.link = link;
                let server = server.clone();
                self.finish(core, what, &server)
            }
            Err(failure) => {
                self.status = "Could not generate private server link.".into();
                core.show_failure(&failure);
                true
            }
        }
    }

    /// Returns whether the window stays open.
    fn finish(&mut self, core: &mut Core, what: Use, server: &Server) -> bool {
        match what {
            Use::Copy => {
                core.copy(server.link.clone());
                self.status = "Link copied.".into();
                true
            }
            Use::Apply => {
                let (place_id, link) = (server.place_id.clone(), server.link.clone());
                core.act(move |app| app.pages.accounts.set_game(&place_id, &link));
                false
            }
        }
    }

    fn table(&mut self, ui: &mut Ui, rect: Rect) {
        const HEADER: f32 = 25.0;
        let s = style();
        let inner = rect.shrink(1.0);
        ui.painter().rect_filled(inner, 3.0, s.input);
        let third = (inner.width() / 3.0).floor();
        let columns = [
            (inner.min.x, third),
            (inner.min.x + third, third),
            (inner.min.x + 2.0 * third, inner.width() - 2.0 * third),
        ];
        let header = area(inner.min.x, inner.min.y, inner.width(), HEADER);
        for ((x, width), name) in columns.into_iter().zip(["Game", "Server Name", "Status"]) {
            let cell = area(x + 5.0, header.min.y, width - 8.0, HEADER);
            text::label(
                ui.painter(),
                cell,
                Align2::LEFT_CENTER,
                name,
                FIELD_FONT,
                s.text,
            );
        }
        let list = Rect::from_min_max(pos2(inner.min.x, header.max.y), inner.max);
        let servers = &self.servers;
        let selected = &mut self.selected;
        Rows {
            height: 22.0,
            count: servers.len(),
            reveal: None,
        }
        .show(ui, "servers", list, |ui, index, row| {
            let server = &servers[index];
            let response = ui.interact(row, ui.scope_id().with(index), Sense::click());
            if response.is_pointer_button_down_on() {
                *selected = Some(index);
            }
            if *selected == Some(index) {
                ui.painter().rect_filled(row, 0.0, s.select);
            }
            let state = if server.active { "Active" } else { "Inactive" };
            for ((x, width), value) in columns.into_iter().zip([&server.game, &server.name, state])
            {
                let cell = area(x + 5.0, row.min.y, width - 10.0, row.height());
                let elide = Elide::Right;
                text::elided(
                    ui.painter(),
                    cell,
                    Align2::LEFT_CENTER,
                    value,
                    FIELD_FONT,
                    s.text,
                    elide,
                );
            }
            if server.link.is_empty() {
                tip(
                    ui,
                    &response,
                    "Roblox did not provide a join link for this server.",
                );
            }
        });
    }
}

impl Dialog for PrivateServers {
    fn title(&self) -> String {
        "Private Server Manager".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        vec2(680.0, 420.0)
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(520.0, 320.0))
    }

    fn modal(&self) -> bool {
        false
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        if !self.opened {
            self.opened = true;
            self.load(core);
        }
        let s = style();
        let window = ui.max_rect();
        let (left, right) = (12.0, window.max.x - 12.0);
        // Two labels, two fields that share the rest, and a button.
        let refresh = dialog_button("Refresh").enabled(!self.loading);
        let button_width = refresh.width(ui.painter());
        let rest = right - left - 47.0 - 45.0 - button_width - 4.0 * 6.0;
        let field = (rest / 2.0).floor();
        let label = |ui: &Ui, x: f32, width: f32, name: &str| {
            text::label(
                ui.painter(),
                area(x, 12.0, width, 34.0),
                Align2::LEFT_CENTER,
                name,
                FIELD_FONT,
                s.text,
            );
        };
        label(ui, left, 47.0, "Account");
        let account = area(left + 53.0, 13.0, field, 32.0);
        let mut reload = false;
        if let Some(account) = combo(
            ui,
            "account",
            account,
            &self.accounts,
            self.account,
            FIELD_FONT,
            true,
        ) {
            self.account = account;
            reload = true;
        }
        let x = account.max.x + 6.0;
        label(ui, x, 45.0, "Place ID");
        let before = self.place_id.clone();
        let response = Field::new("place", &mut self.place_id)
            .placeholder("Optional")
            .show(ui, area(x + 51.0, 12.0, rest - field, 34.0));
        if self.place_id != before {
            self.reset();
        }
        reload |= response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        reload |= refresh
            .show(ui, area(right - button_width, 13.0, button_width, 32.0))
            .clicked();
        if reload {
            self.load(core);
        }

        let bottom = window.max.y - 44.0;
        self.table(
            ui,
            Rect::from_min_max(pos2(left, 52.0), pos2(right, bottom - 29.0)),
        );
        let status = area(left, bottom - 23.0, right - left, 17.0);
        text::label(
            ui.painter(),
            status,
            Align2::LEFT_CENTER,
            &self.status,
            FIELD_FONT,
            s.muted,
        );

        let server = self.selected.and_then(|index| self.servers.get(index));
        let ready = server.is_some() && self.waiting.is_none();
        let missing = server.is_some_and(|server| server.link.is_empty());
        let hint = if ready && missing {
            "This server needs a new join link."
        } else {
            ""
        };
        let mut x = left;
        let mut keep = true;
        for (name, what) in [("Copy Link", Use::Copy), ("Apply to Field", Use::Apply)] {
            let button = dialog_button(name).enabled(ready).tip(hint);
            let width = button.width(ui.painter());
            if button.show(ui, area(x, bottom, width, 32.0)).clicked() {
                keep &= self.use_link(core, what);
            }
            x += width + 6.0;
        }
        let close = dialog_button("Close").font(Font::regular(11.0));
        let width = close.width(ui.painter());
        keep && !close
            .show(ui, area(right - width, bottom, width, 32.0))
            .clicked()
    }
}
