//! Chooses the accounts whose windows are hidden on their own.

use egui::{Align2, Key, Rect, Ui, Vec2, pos2, vec2};

use super::account_picker::AccountPicker;
use super::{ButtonRow, Dialog, dialog_button, modern};
use crate::core::language::shown;
use crate::features::headless;
use crate::ui::account_row::SMALL;
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Look, area};

const TITLE: &str = "Add Auto Hide Account";
const SIDE: f32 = 16.0;
const ABOUT: &str = "The Roblox windows of these accounts are hidden every time they open. \
    Ctrl / Shift to select multiple accounts.";

pub struct AutoHide {
    accounts: AccountPicker,
}

impl AutoHide {
    pub fn new(core: &Core) -> Self {
        let mut accounts = AccountPicker::new(core, &headless::auto_hide(&core.settings));
        accounts.empty = if core.store.accounts().is_empty() {
            "No saved accounts, add one on the Accounts page."
        } else {
            "Every account here already uses Auto Hide."
        };
        Self { accounts }
    }

    fn show_accounts(&mut self, core: &Core, ui: &mut Ui, rect: Rect) -> bool {
        if self.accounts.has_groups() {
            self.accounts.show(core, ui, rect)
        } else {
            self.accounts.show_list(core, ui, rect)
        }
    }

    /// Hides the chosen accounts. Returns whether the window stays open.
    fn finish(&self, core: &mut Core) -> bool {
        let names = self.accounts.chosen();
        let missing = names.is_empty();
        if !missing {
            core.act(move |app| app.set_auto_hide(&names, true));
        }
        missing
    }

    /// The modern interface.
    fn cards(&mut self, core: &mut Core, ui: &mut Ui, label: &str) -> bool {
        let list = modern::about(ui, modern::body(ui), ABOUT);
        let double = self.show_accounts(core, ui, list);
        let missing: &[usize] = if self.accounts.count() == 0 { &[0] } else { &[] };
        match ButtonRow::wide(&[label, "Cancel"]).disabled(missing).show(ui, 0.0, 0.0) {
            Some(1) => false,
            Some(_) => self.finish(core),
            None => !double || self.finish(core),
        }
    }
}

impl Dialog for AutoHide {
    fn title(&self) -> String {
        TITLE.into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        vec2(400.0, 520.0)
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(360.0, 420.0))
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let count = self.accounts.count();
        let label = if count > 1 { format!("Add {count} to Auto Hide") } else { "Add to Auto Hide".into() };
        let s = style();
        if s.modern {
            return self.cards(core, ui, &label);
        }
        let window = ui.max_rect();
        let (left, right, bottom) = (window.min.x + SIDE, window.max.x - SIDE, window.max.y - 14.0);
        let line = |top: f32, height: f32| area(left, window.min.y + top, right - left, height);
        text::label(ui.painter(), line(14.0, 17.0), Align2::LEFT_CENTER, TITLE, Font::bold(13.0), s.text);
        let hint = "These accounts' Roblox windows are hidden every time they open.\n\
            Ctrl / Shift to select multiple accounts.";
        for (index, words) in shown(hint).lines().enumerate() {
            let place = line(39.0 + index as f32 * 15.0, 15.0);
            text::label(ui.painter(), place, Align2::LEFT_CENTER, words, SMALL, s.muted);
        }
        let list = Rect::from_min_max(line(77.0, 0.0).min, pos2(right, bottom - 40.0));
        let double = self.show_accounts(core, ui, list);

        let add = dialog_button(&label).id("add").look(Look::Primary).font(Font::bold(11.0)).enabled(count > 0);
        let width = add.width(ui.painter());
        let add = add.show(ui, area(right - width, bottom - 32.0, width, 32.0));
        let cancel = dialog_button("Cancel");
        let room = cancel.width(ui.painter());
        let cancel = cancel.show(ui, area(right - width - 6.0 - room, bottom - 32.0, room, 32.0));
        if cancel.clicked() {
            return false;
        }
        let enter = !cancel.has_focus() && !add.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if count > 0 && (double || enter || add.clicked()) {
            return self.finish(core);
        }
        true
    }
}
