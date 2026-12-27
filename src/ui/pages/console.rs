//! The messages of the program.

use egui::{Align2, Rect, Ui, pos2};

use crate::features::diagnostics;
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{LogView, Menu, area, button};

const MOST_LINES: usize = 3000;

pub struct ConsolePage {
    log: LogView,
}

impl ConsolePage {
    pub fn new() -> Self {
        Self {
            log: LogView::new(MOST_LINES),
        }
    }

    /// Takes the messages that arrived since the last call.
    pub fn update(&mut self) {
        for line in diagnostics::take_console_lines() {
            self.log.push(&line.text, line.color.map(Into::into));
        }
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (left, right) = (rect.min.x + 10.0, rect.max.x - 10.0);
        let title = area(left, rect.min.y + 10.0, right - left, 17.0);
        text::label(
            ui.painter(),
            title,
            Align2::LEFT_CENTER,
            "Console",
            Font::bold(13.0),
            s.text,
        );

        let bottom = rect.max.y - 10.0;
        let view = Rect::from_min_max(pos2(left, rect.min.y + 35.0), pos2(right, bottom - 40.0));
        let id = ui.scope_id().with("console");
        if let Some(at) = self.log.show(ui, id, view) {
            let mut menu: Menu<Action> = Menu::default();
            let copy = |app: &mut App| {
                let text = app.pages.console.log.selected_text();
                app.core.copy(text);
            };
            menu.add("Copy", Box::new(copy))
                .shortcut("Ctrl+C")
                .enabled(self.log.has_selection());
            menu.line();
            let all = |app: &mut App| app.pages.console.log.select_all();
            menu.add("Select All", Box::new(all)).shortcut("Ctrl+A");
            core.open_menu(at, menu);
        }

        let width = ((right - left - 6.0) / 2.0).ceil();
        if button("Copy")
            .left()
            .show(ui, area(left, bottom - 32.0, width, 32.0))
            .clicked()
        {
            core.copy(self.log.text());
        }
        let clear =
            Rect::from_min_max(pos2(left + width + 6.0, bottom - 32.0), pos2(right, bottom));
        if button("Clear").left().show(ui, clear).clicked() {
            self.log.clear();
        }
    }
}
