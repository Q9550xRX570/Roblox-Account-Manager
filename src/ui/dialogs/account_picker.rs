//! A list to choose saved accounts from, with a tab for every group.

use std::collections::HashSet;

use egui::{Rect, Ui, pos2, vec2};

use crate::accounts::store::Account;
use crate::ui::account_row::{AccountRow, ROW, SMALL};
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{ListBox, Look, Selection, area, button, list_frame, strip};

#[derive(Default)]
pub struct AccountPicker {
    groups: Vec<String>,
    group: Option<String>,
    accounts: Vec<Account>,
    /// Accounts that are not offered, in lower case.
    without: HashSet<String>,
    selection: Selection,
    /// Marks accounts that are signed out.
    pub warns: bool,
    /// Replaces the list when it is empty.
    pub empty: &'static str,
}

impl AccountPicker {
    pub fn new(core: &Core, without: &[String]) -> Self {
        let mut picker = Self {
            groups: core.groups.names(),
            without: without.iter().map(|name| name.to_lowercase()).collect(),
            selection: Selection::several(),
            ..Self::default()
        };
        picker.show_group(core, None);
        picker
    }

    pub fn has_groups(&self) -> bool {
        !self.groups.is_empty()
    }

    fn show_group(&mut self, core: &Core, group: Option<String>) {
        let assignments = core.groups.assignments();
        self.accounts = core.store.accounts();
        self.accounts.retain(|account| {
            let here = group.is_none() || assignments.get(&account.username) == group.as_ref();
            here && !self.without.contains(&account.username.to_lowercase())
        });
        self.group = group;
        self.selection.clear();
    }

    /// Names of the chosen accounts.
    pub fn chosen(&self) -> Vec<String> {
        self.selection
            .rows()
            .map(|row| self.accounts[row].username.clone())
            .collect()
    }

    pub fn count(&self) -> usize {
        self.selection.rows().count()
    }

    /// The tabs of the groups, 28 pixels high.
    pub fn show_tabs(&mut self, core: &Core, ui: &mut Ui, rect: Rect) {
        let font = Font::regular(10.0);
        let names = std::iter::once(None).chain(self.groups.iter().map(|name| Some(name.as_str())));
        let tabs: Vec<(Option<&str>, f32)> = names
            .map(|name| {
                (
                    name,
                    button(name.unwrap_or("All")).font(font).width(ui.painter()),
                )
            })
            .collect();
        let length = tabs.iter().map(|(_, width)| width + 4.0).sum::<f32>() - 4.0;
        let mut picked = None;
        strip(ui, "groups", rect, vec2(length, 24.0), |ui, corner| {
            let mut x = corner.x;
            for (name, width) in &tabs {
                let look = Look::TextTab(self.group.as_deref() == *name);
                let tab = button(name.unwrap_or("All"))
                    .id(("group", name))
                    .look(look)
                    .font(font);
                if tab.show(ui, area(x, corner.y, *width, 24.0)).clicked() {
                    picked = Some(name.map(str::to_owned));
                }
                x += width + 4.0;
            }
        });
        if let Some(group) = picked {
            self.show_group(core, group);
        }
    }

    /// Returns whether an account was clicked twice.
    pub fn show_list(&mut self, core: &Core, ui: &mut Ui, rect: Rect) -> bool {
        let inner = list_frame(ui, rect);
        if self.accounts.is_empty() {
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            let color = style().muted;
            text::label(
                ui.painter(),
                line,
                egui::Align2::LEFT_CENTER,
                self.empty,
                SMALL,
                color,
            );
            return false;
        }
        let list = ListBox {
            height: ROW,
            count: self.accounts.len(),
            selection: &mut self.selection,
        };
        let clicks = list.show(ui, "accounts", inner, |ui, index, rect, selected| {
            let account = &self.accounts[index];
            let current = core.store.get(&account.username);
            let flagged =
                self.warns && current.is_some_and(|account| account.cookie_valid == Some(false));
            let row = AccountRow::new(core, ui, rect, &account.user_id, selected, flagged);
            let name = row.name(&account.username);
            row.note(&account.note);
            if flagged {
                row.explain(
                    ui,
                    name,
                    &account.username,
                    &core.cookie_status(&account.username, true),
                );
            }
        });
        clicks.double.is_some()
    }

    /// Tabs with the list below them.
    pub fn show(&mut self, core: &Core, ui: &mut Ui, rect: Rect) -> bool {
        self.show_tabs(core, ui, area(rect.min.x, rect.min.y, rect.width(), 28.0));
        self.show_list(
            core,
            ui,
            Rect::from_min_max(pos2(rect.min.x, rect.min.y + 36.0), rect.max),
        )
    }
}
