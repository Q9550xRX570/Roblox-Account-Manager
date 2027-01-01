//! The Roblox entries of Bitwarden, to use their passwords.

use egui::{Align2, Rect, Ui, Vec2, pos2, vec2};

use super::{ButtonRow, Dialog, modern};
use crate::features::bitwarden::Login;
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::pages::modern::{SMALL, card, with_scroll_bar};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{ListBox, Selection, list_frame};

const ABOUT: &str = "\
    Choose one or several entries with Ctrl and Shift. Sign In opens the browser and fills in the name \
                     and the password. Update gives accounts that are here already the password from Bitwarden.";

pub struct BitwardenLogins {
    logins: Vec<Login>,
    selection: Selection,
}

impl BitwardenLogins {
    pub fn new(logins: Vec<Login>) -> Self {
        Self { logins, selection: Selection::several() }
    }

    fn chosen(&self) -> Vec<Login> {
        self.selection.rows().filter_map(|row| self.logins.get(row).cloned()).collect()
    }

    fn list(&mut self, core: &Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (inner, height) = if s.modern { (with_scroll_bar(rect), 46.0) } else { (list_frame(ui, rect), 26.0) };
        let logins = &self.logins;
        let known = core.store.names();
        let list = ListBox { height, count: logins.len(), selection: &mut self.selection };
        list.show(ui, "bitwarden", inner, |ui, index, row, selected| {
            let place = if s.modern { Rect::from_min_max(row.min, pos2(rect.max.x, row.max.y - 6.0)) } else { row };
            if s.modern {
                ui.painter().add(card(place, selected, ui.rect_contains_pointer(place)));
            } else if selected {
                ui.painter().rect_filled(place, 0.0, s.select);
            }
            let login = &logins[index];
            let room = Rect::from_min_max(pos2(place.min.x + 14.0, place.min.y), pos2(place.max.x - 12.0, place.max.y));
            let name = Font::semibold(12.0);
            let left = room.with_max_x(room.min.x + (room.width() * 0.5).floor());
            text::verbatim(|| {
                text::elided(ui.painter(), left, Align2::LEFT_CENTER, &login.username, name, s.text, Elide::Right)
            });
            let is_known = known.iter().any(|name| name.eq_ignore_ascii_case(&login.username));
            let (label, color) = if is_known { ("Saved here", s.success) } else { (login.title.as_str(), s.muted) };
            let rest = room.with_min_x(left.max.x + 12.0);
            text::elided(ui.painter(), rest, Align2::RIGHT_CENTER, label, SMALL, color, Elide::Right);
        });
    }
}

impl Dialog for BitwardenLogins {
    fn title(&self) -> String {
        "Bitwarden".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        if style().modern { vec2(560.0, 480.0) } else { vec2(500.0, 420.0) }
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(460.0, 320.0))
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let window = ui.max_rect();
        let body = if style().modern {
            modern::body(ui)
        } else {
            Rect::from_min_max(window.min + vec2(16.0, 14.0), window.max - vec2(16.0, 60.0))
        };
        let list = modern::about(ui, body, ABOUT);
        self.list(core, ui, list);
        let chosen = self.chosen();
        let disabled: &[usize] = match chosen.len() {
            0 => &[0, 1, 2],
            1 => &[],
            _ => &[2],
        };
        let buttons =
            ButtonRow::wide(&["Sign In", "Update", "Copy Password", "Close"]).default(None).disabled(disabled);
        match buttons.show(ui, window.max.x - 16.0, window.max.y - 46.0) {
            Some(0) => {
                let pairs = chosen.into_iter().map(|login| (login.username, login.password)).collect();
                core.act(move |app| app.import_passwords(pairs));
                false
            }
            Some(1) => {
                core.act(move |app| app.take_passwords(&chosen));
                true
            }
            Some(2) => {
                if let [login] = chosen.as_slice() {
                    core.copy_secret(login.password.clone());
                }
                true
            }
            Some(_) => false,
            None => true,
        }
    }
}
