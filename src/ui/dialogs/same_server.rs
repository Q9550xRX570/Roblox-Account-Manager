//! Shows how several accounts get into the same server, and can stop it.

use egui::{Align2, Color32, Rect, Ui, Vec2, pos2, vec2};

use super::{ButtonRow, Dialog, modern};
use crate::features::same_server::{Doing, Progress, Stage};
use crate::ui::account_row::{AccountRow, ROW, paint_avatar};
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::pages::modern::{SMALL, card, state, with_scroll_bar};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Rows, area, list_frame};

const WIDTH: f32 = 400.0;
/// Height of an account in the modern interface.
const CARD: f32 = 46.0;
/// So many accounts are shown without scrolling.
const MOST: usize = 9;
/// Two lines about what happens, with the room below them.
const ABOUT: f32 = 40.0;

pub struct SameServerProgress {
    accounts: usize,
}

impl SameServerProgress {
    pub fn new(accounts: usize) -> Self {
        Self { accounts }
    }

    fn list_height(&self) -> f32 {
        let rows = self.accounts.clamp(2, MOST) as f32;
        if style().modern { rows * CARD } else { rows * ROW + 10.0 }
    }
}

/// What happens right now, in one or two lines.
fn describe(progress: &Progress) -> String {
    let (together, all) = (progress.together(), progress.accounts.len());
    let text = match &progress.doing {
        Doing::Searching => "Looking for a server with room for all of them...".to_owned(),
        Doing::Launching => "Starting the accounts...".to_owned(),
        Doing::Checking => format!("{together} of {all} are together. Waiting until the others have loaded..."),
        Doing::Ended(result) => return result.clone(),
    };
    if progress.attempt > 1 { format!("Try {} of {}. {text}", progress.attempt, progress.tries) } else { text }
}

fn color(stage: Stage) -> Color32 {
    let s = style();
    match stage {
        Stage::Together => s.success,
        Stage::Waiting => s.muted,
        Stage::Loading => s.warning,
        Stage::Elsewhere | Stage::Stuck | Stage::Closed | Stage::Failed | Stage::Unknown => s.error,
    }
}

fn paint_account(core: &Core, ui: &Ui, row: Rect, name: &str, stage: Stage) {
    let s = style();
    let user_id = core.store.get(name).map(|account| account.user_id).unwrap_or_default();
    if !s.modern {
        let line = AccountRow::new(core, ui, row, &user_id, false, false);
        line.name(name);
        line.end(stage.name(), SMALL, color(stage));
        return;
    }
    let rect = row.with_max_y(row.max.y - 6.0);
    ui.painter().add(card(rect, false, false));
    paint_avatar(core, ui.painter(), area(rect.min.x + 9.0, rect.center().y - 13.0, 26.0, 26.0), &user_id);
    let pill = state(ui.painter(), rect.with_max_x(rect.max.x - 10.0), stage.name(), color(stage));
    let room = Rect::from_min_max(pos2(rect.min.x + 45.0, rect.min.y), pos2(pill.min.x - 10.0, rect.max.y));
    let font = Font::semibold(12.0);
    text::verbatim(|| text::elided(ui.painter(), room, Align2::LEFT_CENTER, name, font, s.text, Elide::Right));
}

impl Dialog for SameServerProgress {
    fn title(&self) -> String {
        "Same Server".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        if style().modern {
            modern::size(WIDTH, ABOUT + self.list_height())
        } else {
            vec2(WIDTH + 32.0, 16.0 + ABOUT + self.list_height() + 60.0)
        }
    }

    /// The accounts can be used while it goes on.
    fn modal(&self) -> bool {
        false
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let Some(progress) = core.same_server.progress() else { return false };
        let s = style();
        let window = ui.max_rect();
        let body = if s.modern {
            modern::body(ui)
        } else {
            Rect::from_min_max(window.min + vec2(16.0, 16.0), window.max - vec2(16.0, 60.0))
        };
        let mut lines = text::wrap(ui.ctx(), &describe(&progress), SMALL, body.width());
        lines.truncate(2);
        text::paint_lines(ui, body.min.x, body.min.y, &lines, SMALL, s.muted);
        let list = body.with_min_y(body.min.y + ABOUT);
        let inner = if s.modern { with_scroll_bar(list) } else { list_frame(ui, list) };
        let height = if s.modern { CARD } else { ROW };
        let rows = Rows { height, count: progress.accounts.len(), reveal: None };
        rows.show(ui, "same server", inner, |ui, index, row| {
            let (name, stage) = &progress.accounts[index];
            let row = if s.modern { row.with_max_x(list.max.x) } else { row };
            paint_account(core, ui, row, name, *stage);
        });

        let (right, top) = (window.max.x - 16.0, window.max.y - 46.0);
        if !progress.is_running() {
            return ButtonRow::wide(&["Close"]).show(ui, right, top).is_none();
        }
        let mut buttons = ButtonRow::wide(&["Stop", "Hide"]).default(None);
        (buttons.main, buttons.danger) = (None, Some(0));
        match buttons.show(ui, right, top) {
            Some(0) => {
                core.same_server.stop();
                true
            }
            Some(_) => false,
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::headless::testing;
    use crate::ui::style::Interface;

    #[test]
    fn it_can_be_hidden_and_closes_at_the_end() {
        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = testing::stage(folder.path());
            stage.app.set_interface(interface);
            let accounts = vec![("A".to_owned(), Stage::Together), ("B".to_owned(), Stage::Loading)];
            let progress = Progress { accounts, attempt: 1, tries: 4, doing: Doing::Checking };
            for doing in [Doing::Checking, Doing::Ended("Done".into())] {
                stage.app.core.same_server.show(Progress { doing, ..progress.clone() });
                stage.app.core.open(SameServerProgress::new(2));
                stage.settle();
                let dialog = stage.dialog();
                let (width, height) = stage.windows[&dialog].image().dimensions();
                // "Hide" or "Close", they are at different ends of the row.
                let modern = interface == Interface::Modern;
                let running = stage.app.core.same_server.progress().unwrap().is_running();
                let from_right = if modern && running { 150.0 } else { 50.0 };
                let at = (width as f32 - from_right, height as f32 - if modern { 41.0 } else { 30.0 });
                stage.press(dialog, at, egui::PointerButton::Primary);
                stage.settle();
                assert!(stage.titles().is_empty(), "{interface:?} {running}");
            }
        }
    }

    #[test]
    fn the_second_try_is_counted() {
        let accounts = vec![("A".to_owned(), Stage::Together), ("B".to_owned(), Stage::Loading)];
        let progress = Progress { accounts, attempt: 2, tries: 4, doing: Doing::Checking };
        assert!(describe(&progress).starts_with("Try 2 of 4. 1 of 2 are together."));
    }
}
