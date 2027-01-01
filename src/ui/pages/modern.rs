//! Parts that several pages of the modern interface have.

use std::cell::Cell;

use egui::epaint::RectShape;
use egui::{Align2, Color32, Painter, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::accounts::store::Account;
use crate::core::language::{self, Language, shown};
use crate::ui::account_row::paint_avatar;
use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::form::Form;
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Look, SCROLL_BAR, Scroll, area, button, clipped, tip};

/// Room at the left and the right of every page.
pub const SIDE: f32 = 24.0;
/// Room for the buttons of the window.
pub const WINDOW_BUTTONS: f32 = 122.0;
/// Height of an account in a list, with the room below its card.
pub const ACCOUNT: f32 = 66.0;
/// The same for a card with only one line.
pub const ACCOUNT_LINE: f32 = 46.0;
pub const NAME: Font = Font::semibold(13.0);
pub const SMALL: Font = Font::regular(11.0);

/// `2 accounts`, but `1 account`.
pub fn several(count: usize, one: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {one}s") }
}

/// The background of a card.
pub fn card(rect: Rect, selected: bool, hovered: bool) -> Shape {
    let s = style();
    let (fill, line) = match (selected, hovered) {
        (true, _) => (s.select, s.accent),
        (false, true) => (s.raised, s.hover),
        (false, false) => (s.input, s.line),
    };
    RectShape::new(rect, 12.0, fill, Stroke::new(1.0, line), StrokeKind::Inside).into()
}

/// Explains a page below its name. Returns the room for its contents.
pub fn about(ui: &Ui, rect: Rect, words: &str) -> Rect {
    let line = area(rect.min.x + SIDE, rect.min.y + 50.0, rect.width() - 2.0 * SIDE, 16.0);
    let lines = text::wrap(ui.ctx(), words, SMALL, line.width());
    text::paint_lines(ui, line.min.x, line.min.y, &lines, SMALL, style().muted);
    let top = line.max.y + 12.0 + lines.len().saturating_sub(1) as f32 * SMALL.line_height();
    Rect::from_min_max(pos2(line.min.x, top), pos2(line.max.x, rect.max.y - 10.0))
}

/// The room for a list or something else that scrolls. The bar has its place beside it.
pub fn with_scroll_bar(rect: Rect) -> Rect {
    rect.with_max_x(rect.max.x + SCROLL_BAR)
}

/// Shows a form that scrolls when it is higher than its room.
pub fn show_form(core: &mut Core, ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Form)) {
    let slot = ui.scope_id().with("height of the form");
    let before = ui.data(|data| data.get_temp::<f32>(slot)).unwrap_or(0.0);
    let scroll = Scroll::vertical(ui, "form", with_scroll_bar(rect), before);
    let origin = scroll.origin();
    let height = clipped(ui, "form", scroll.view, |ui| {
        let mut form = Form::new(core, ui, origin, rect.width());
        add(&mut form);
        form.finish()
    });
    if height != before {
        ui.data_mut(|data| data.insert_temp(slot, height));
        ui.ctx().request_repaint();
    }
    scroll.finish(ui);
}

/// Divides a row from its right end.
pub struct FromRight {
    row: Rect,
    gap: f32,
}

impl FromRight {
    pub fn new(row: Rect) -> Self {
        Self { row, gap: 8.0 }
    }

    /// The row next to the name of a page.
    pub fn head(ui: &Ui, page: Rect) -> Self {
        // A page in its own window fills it and has the buttons of Windows.
        let own_window = page.min.x < ui.ctx().content_rect().min.x + 4.0;
        let right = page.max.x - if own_window { SIDE } else { WINDOW_BUTTONS };
        Self::new(Rect::from_min_max(pos2(page.min.x, page.min.y + 10.0), pos2(right, page.min.y + 42.0)))
    }

    pub fn place(&mut self, width: f32) -> Rect {
        let place = self.row.with_min_x(self.row.max.x - width);
        self.row.max.x = place.min.x - self.gap;
        place
    }

    /// What is left.
    pub fn rest(&self) -> Rect {
        self.row
    }
}

/// Shows a state in its color. `rect` is the room, the state is at its right end.
pub fn state(painter: &Painter, rect: Rect, label: &str, color: Color32) -> Rect {
    let width = (text::width(painter, label, SMALL).ceil() + 30.0).min(rect.width());
    let place = area(rect.max.x - width, rect.center().y - 12.0, width, 24.0);
    painter.rect_filled(place, 12.0, color.gamma_multiply(0.14));
    painter.circle_filled(pos2(place.min.x + 13.0, place.center().y), 3.0, color);
    let words = Rect::from_min_max(pos2(place.min.x + 21.0, place.min.y), pos2(place.max.x - 6.0, place.max.y));
    text::elided(painter, words, Align2::LEFT_CENTER, label, SMALL, color, Elide::Right);
    place
}

/// What a list without accounts shows.
pub fn empty(ui: &Ui, rect: Rect, icon: Icon, title: &str, words: &str) {
    let s = style();
    let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(rect));
    let center = pos2(rect.center().x, rect.min.y + (rect.height() * 0.42).max(28.0)).round();
    painter.circle_filled(center - vec2(0.0, 20.0), 28.0, s.input);
    icon.paint(&painter, center - vec2(12.0, 32.0), 24.0, s.muted);
    for (label, font, color, y) in [(title, NAME, s.text, 22.0), (words, SMALL, s.muted, 42.0)] {
        let line = area(rect.min.x, center.y + y, rect.width(), 16.0);
        text::label(&painter, line, Align2::CENTER_CENTER, label, font, color);
    }
}

/// A card with an account that is as wide as its list. The parts at its right end are added
/// first, the names get the rest.
pub struct AccountCard {
    painter: Painter,
    rect: Rect,
    /// Where the next part at the right ends.
    end: Cell<f32>,
}

impl AccountCard {
    pub fn new(core: &Core, ui: &Ui, row: Rect, user_id: &str, selected: bool) -> Self {
        let rect = row.with_max_y(row.max.y - 8.0);
        let hovered = ui.rect_contains_pointer(rect);
        ui.painter().add(card(rect, selected, hovered));
        let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(rect.shrink(1.0)));
        paint_avatar(core, &painter, area(rect.min.x + 11.0, rect.center().y - 19.0, 38.0, 38.0), user_id);
        Self { painter, rect, end: Cell::new(rect.max.x - 12.0) }
    }

    fn room(&self) -> Rect {
        Rect::from_min_max(pos2(self.rect.min.x + 60.0, self.rect.min.y), pos2(self.end.get(), self.rect.max.y))
    }

    /// A small button with an icon. Returns whether it was clicked.
    pub fn button(&self, ui: &mut Ui, icon: Icon, salt: impl egui::AsIdSalt, enabled: bool, hint: &str) -> bool {
        let place = area(self.end.get() - 30.0, self.rect.center().y - 15.0, 30.0, 30.0);
        self.end.set(place.min.x - 4.0);
        let button = button("").icon(icon).look(Look::Title).id(salt).enabled(enabled).tip(hint);
        button.show(ui, place).clicked()
    }

    /// The state of the account, with an explanation.
    pub fn state(&self, ui: &Ui, label: &str, color: Color32, salt: impl egui::AsIdSalt, hint: &str) {
        let room = self.room();
        let label = shown(label);
        let (first, rest) = label.split_at(label.chars().next().map_or(0, char::len_utf8));
        let is_turkish = language::current() == Language::Turkish;
        let label = if first == "i" && is_turkish { "İ".to_owned() } else { first.to_uppercase() } + rest;
        let place = text::verbatim(|| state(&self.painter, room.with_max_x(room.max.x - 6.0), &label, color));
        self.end.set(place.min.x - 10.0);
        tip(ui, &ui.interact(place, ui.scope_id().with(("state", salt)), Sense::hover()), hint);
    }

    /// The name and a line below it.
    pub fn names(&self, name: &str, line: &str, color: Color32) {
        let room = self.room();
        let top = room.center().y - if line.is_empty() { 8.0 } else { 17.0 };
        let name = (text::verbatim(|| shown(name)), NAME, style().text, top);
        for (label, font, color, y) in [name, (shown(line), SMALL, color, top + 18.0)] {
            let place = area(room.min.x, y, room.width().max(0.0), 16.0);
            let label = text::verbatim(|| text::shorten(&self.painter, &label, font, place.width(), Elide::Right));
            text::finished(&self.painter, place, Align2::LEFT_CENTER, &label, font, color);
        }
    }
}

/// A lower card for windows in which accounts are chosen. The note is at its right end, in place
/// of it a problem is shown.
pub fn account_line(core: &Core, ui: &Ui, row: Rect, account: &Account, selected: bool, problem: Option<&str>) {
    let s = style();
    let rect = row.with_max_y(row.max.y - 6.0);
    ui.painter().add(card(rect, selected, ui.rect_contains_pointer(rect)));
    let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(rect.shrink(1.0)));
    paint_avatar(core, &painter, area(rect.min.x + 9.0, rect.center().y - 13.0, 26.0, 26.0), &account.user_id);
    let room = Rect::from_min_max(pos2(rect.min.x + 45.0, rect.min.y), pos2(rect.max.x - 14.0, rect.max.y));
    let name = Font::semibold(12.0);
    let painted = text::verbatim(|| {
        text::elided(&painter, room, Align2::LEFT_CENTER, &account.username, name, s.text, Elide::Right)
    });
    let (label, color) = problem.map_or((account.note.as_str(), s.note), |problem| (problem, s.warning));
    let rest = room.with_min_x((painted.max.x + 12.0).min(room.max.x));
    let paint = || text::elided(&painter, rest, Align2::RIGHT_CENTER, label, SMALL, color, Elide::Right);
    if problem.is_some() { paint() } else { text::verbatim(paint) };
}

#[cfg(test)]
mod tests {
    use crate::features::auto_rejoin::Config;
    use crate::features::headless::auto_hide;
    use crate::ui::headless::{Stage, testing};
    use crate::ui::host::Shell;
    use crate::ui::pages::Page;
    use crate::ui::pages::settings::Section;
    use crate::ui::recorder::KeyInput;
    use crate::ui::style::Interface;
    use crate::ui::window::WindowKey;

    /// The program with a page, in a window that is 1000 x 620.
    fn stage(folder: &std::path::Path, page: Page) -> Stage {
        let mut stage = testing::stage(folder);
        stage.app.set_interface(Interface::Modern);
        stage.app.pages.settings.open(Section::General);
        stage.app.open_page(page);
        stage.settle();
        stage
    }

    #[test]
    fn settings_have_switches() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path(), Page::Settings);
        let confirms = |stage: &Stage| stage.app.core.settings.flag("confirm_before_launch", false);
        stage.click((943.0, 251.0));
        assert!(confirms(&stage));
        // The name belongs to it.
        stage.click((690.0, 251.0));
        assert!(!confirms(&stage));
        // Between two cards.
        stage.click((690.0, 202.0));
        assert!(!confirms(&stage));

        // The third tab.
        stage.click((407.0, 77.0));
        assert!(stage.app.pages.settings.shows(Section::Themes));
    }

    #[test]
    fn the_buttons_of_an_account_belong_to_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path(), Page::AutoRejoin);
        let config = Config { place_id: "1".into(), ..Config::default() };
        stage.app.save_rejoin(&["A".into(), "B".into()], &config);
        stage.settle();
        let (first, second) = (162.0, 228.0);
        stage.click((940.0, second));
        let dialog = stage.dialog();
        assert!(stage.windows[&dialog].image().width() > 0);
        assert_eq!(stage.app.core.auto_rejoin.configs().len(), 2);
        stage.app.news(dialog, crate::ui::window::WindowNews::CloseRequested);
        stage.settle();

        stage.app.core.save_setting("headless_auto_hide_accounts", vec!["A", "B"]);
        stage.app.open_page(Page::Headless);
        stage.settle();
        // The list starts below the switch and the interval.
        stage.click((940.0, first + 20.0 + 66.0));
        assert_eq!(auto_hide(&stage.app.core.settings), ["A"]);
    }

    #[test]
    fn a_key_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path(), Page::AntiAfk);
        stage.click((901.0, 133.0));
        let key = KeyInput { name: "f8".into(), pressed: true, ..KeyInput::default() };
        assert!(stage.app.key(WindowKey::Main, &key));
        assert_eq!(stage.app.pages.anti_afk.config.key, "f8");
    }

    #[test]
    fn pages_in_their_own_window_can_be_small() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path(), Page::Accounts);
        for page in [
            Page::AutoRejoin,
            Page::AntiAfk,
            Page::MultiRoblox,
            Page::Headless,
            Page::Clients,
            Page::Settings,
            Page::Console,
        ] {
            stage.app.detach(page);
            for size in [egui::vec2(480.0, 360.0), egui::vec2(160.0, 31.0), egui::vec2(1.0, 1.0)] {
                stage.app.news(WindowKey::Page(page), crate::ui::window::WindowNews::Resized(size));
                stage.settle();
            }
        }
    }
}
