//! Chooses the accounts Anti-AFK presses a key for.

use egui::{Key, Rect, Ui, Vec2, vec2};

use super::account_picker::AccountPicker;
use super::{ButtonRow, Dialog, modern};
use crate::ui::app::Core;
use crate::ui::pages::modern::SMALL;
use crate::ui::style::style;
use crate::ui::text;

const ABOUT: &str = "A key is only pressed in the games of these accounts, the others are left alone. \
    Ctrl / Shift to select multiple accounts.";

pub struct AntiAfkAccounts {
    accounts: AccountPicker,
}

impl AntiAfkAccounts {
    pub fn new(core: &Core, chosen: &[String]) -> Self {
        let mut accounts = AccountPicker::new(core, &[]);
        accounts.empty = "No saved accounts, add one on the Accounts page.";
        accounts.choose(chosen);
        Self { accounts }
    }
}

impl Dialog for AntiAfkAccounts {
    fn title(&self) -> String {
        "Accounts for Anti-AFK".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        vec2(400.0, 520.0)
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(360.0, 360.0))
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let window = ui.max_rect();
        let body = if style().modern {
            modern::body(ui)
        } else {
            Rect::from_min_max(window.min + vec2(16.0, 14.0), window.max - vec2(16.0, 60.0))
        };
        let lines = text::wrap(ui.ctx(), ABOUT, SMALL, body.width());
        text::paint_lines(ui, body.min.x, body.min.y, &lines, SMALL, style().muted);
        let top = body.min.y + lines.len() as f32 * SMALL.line_height() + 12.0;
        let double = self.accounts.show_list(core, ui, body.with_min_y(top));
        let missing: &[usize] = if self.accounts.count() == 0 { &[0] } else { &[] };
        let buttons = ButtonRow::wide(&["Save", "Cancel"]).default(None).disabled(missing);
        let pressed = buttons.show(ui, window.max.x - 16.0, window.max.y - 46.0);
        let enter = pressed.is_none() && ui.input(|input| input.key_pressed(Key::Enter));
        match pressed {
            Some(1) => return false,
            None if !double && !enter => return true,
            _ => {}
        }
        let names = self.accounts.chosen();
        if names.is_empty() {
            return true;
        }
        core.act(move |app| {
            (app.pages.anti_afk.config.only_chosen, app.pages.anti_afk.config.accounts) = (true, names);
            app.change_anti_afk();
        });
        false
    }
}
