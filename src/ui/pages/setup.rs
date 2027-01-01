//! The first page: chooses the interface with a picture of each one, and how the accounts are protected.

use egui::{Align2, Color32, Key, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::form::font;
use super::modern::{self, NAME, SIDE, SMALL};
use crate::accounts::encryption::Method;
use crate::core::Settings;
use crate::ui::app::{App, Core};
use crate::ui::dialogs::Message;
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pictures::{self, Shape};
use crate::ui::style::{Interface, style};
use crate::ui::text;
use crate::ui::widgets::{Button, FIELD_FONT, Field, Look, area, button};

const FONT: Font = Font::regular(11.0);
const OPTIONS: [(Method, &str, &str, Icon); 3] = [
    (Method::Hardware, "Hardware Encryption", "Tied to this PC. No password needed. Not portable.", Icon::Shield),
    (Method::Password, "Password Encryption", "Portable across PCs. No recovery if password is lost.", Icon::Lock),
    (Method::None, "No Encryption", "Cookies stored in plain text. Not secure.", Icon::Eye),
];
const CAPTIONS: [&str; 2] = ["Enter your password (min. 8 characters):", "Confirm password:"];
/// Height of the pictures of the interfaces, compared with their width. They come from `tools/previews.sh`.
const PICTURE: f32 = 560.0 / 900.0;
/// Room around the picture in its card.
const INSET: f32 = 10.0;
/// Height of the buttons at the bottom in the modern interface.
const BUTTON: f32 = 34.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Interface,
    Encryption,
    Password,
}

pub struct SetupPage {
    step: Step,
    interface: Interface,
    method: Method,
    opened: bool,
    passwords: [String; 2],
    error: &'static str,
}

/// Whether the user still has to answer something before the other pages are shown.
pub fn is_needed(core: &Core) -> bool {
    !core.store.config.is_setup_complete() || !was_interface_chosen(&core.settings)
}

/// Settings that cannot be read right now may have the answer, so nobody is asked again.
fn was_interface_chosen(settings: &Settings) -> bool {
    settings.get(Interface::SETTING).is_some() || !settings.is_readable()
}

fn about(interface: Interface) -> &'static str {
    match interface {
        Interface::Classic => "The well-known look. Small and simple, everything is close together.",
        Interface::Modern => "Round cards with big pictures of the accounts and a bar at the bottom to launch them.",
    }
}

fn picture(interface: Interface) -> &'static [u8] {
    match interface {
        Interface::Classic => include_bytes!("../../../assets/interface/classic.png"),
        Interface::Modern => include_bytes!("../../../assets/interface/modern.png"),
    }
}

/// The background of something that can be chosen. Returns whether it was clicked, and clicked twice.
fn choice(ui: &mut Ui, rect: Rect, salt: &str, chosen: bool) -> (bool, bool) {
    let response = if style().modern {
        let response = ui.interact(rect, ui.scope_id().with(salt), Sense::click());
        ui.painter().add(modern::card(rect, chosen, response.hovered()));
        if response.has_focus() {
            let line = Stroke::new(1.0, style().text);
            ui.painter().rect_stroke(rect, 12.0, line, StrokeKind::Inside);
        }
        response
    } else {
        button("").look(Look::Choice(chosen)).id(salt).show(ui, rect)
    };
    (response.clicked(), response.double_clicked())
}

/// The circle that shows which one is chosen.
fn mark(ui: &Ui, center: egui::Pos2, chosen: bool) {
    let s = style();
    let line = if chosen { s.accent } else { s.muted };
    ui.painter().circle_stroke(center, 6.5, Stroke::new(1.5, line));
    if chosen {
        ui.painter().circle_filled(center, 3.5, line);
    }
}

impl SetupPage {
    pub fn new(core: &Core) -> Self {
        Self {
            step: Step::Interface,
            interface: core.appearance.interface(),
            method: Method::Password,
            opened: false,
            passwords: Default::default(),
            error: "",
        }
    }

    /// The interface was chosen, the accounts have to be protected as well.
    pub fn ask_for_encryption(&mut self) {
        self.step = Step::Encryption;
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        if style().modern {
            let words = match self.step {
                Step::Interface => "Choose how the program looks. You can change it at any time in Settings > General.",
                Step::Encryption => "Your account cookies are stored on this computer. Choose how they are protected.",
                Step::Password => "Your accounts can only be opened with this password.",
            };
            let room = modern::about(ui, rect, words);
            // As much room below the buttons as beside them.
            let foot = area(room.min.x, rect.max.y - SIDE - BUTTON, room.width(), BUTTON);
            let body = room.with_max_y(foot.min.y - 14.0);
            match self.step {
                Step::Interface => self.interfaces(core, ui, body, foot),
                Step::Encryption => self.modern_methods(core, ui, body, foot),
                Step::Password => self.modern_password(core, ui, body, foot),
            }
            return;
        }
        let inside = Rect::from_min_max(rect.min + vec2(28.0, 22.0), rect.max - vec2(28.0, 20.0));
        let foot = inside.with_min_y(inside.max.y - 32.0);
        let (title, words) = match self.step {
            Step::Interface => (
                "Choose your interface",
                "This is how the program looks. You can change it at any time in Settings > General.",
            ),
            _ => (
                "Choose your encryption method",
                "Your account cookies will be stored locally. Choose how they are protected.",
            ),
        };
        let body = classic_head(ui, inside, title, words).with_max_y(foot.min.y - 14.0);
        match self.step {
            Step::Interface => self.interfaces(core, ui, body, foot),
            Step::Encryption => self.methods(core, ui, body, foot),
            Step::Password => self.password(core, ui, body, foot),
        }
    }

    /// Two big cards with a picture of each interface.
    fn interfaces(&mut self, core: &mut Core, ui: &mut Ui, body: Rect, foot: Rect) {
        const GAP: f32 = 14.0;
        const NAME_ROW: f32 = 20.0;
        let s = style();
        let lines = Interface::ALL
            .map(about)
            .map(|words| text::wrap(ui.ctx(), words, SMALL, ((body.width() - GAP) / 2.0).floor() - 2.0 * INSET - 4.0));
        let words = lines.iter().map(Vec::len).max().unwrap_or(1) as f32 * SMALL.line_height();
        let below = 12.0 + NAME_ROW + 4.0 + words + 14.0;
        // The picture gets smaller when the window is low.
        let widest = ((body.width() - GAP) / 2.0).floor();
        let height = ((widest - 2.0 * INSET) * PICTURE).min(body.height() - INSET - below).max(1.0).floor();
        let mut chosen = None;
        for (index, interface) in Interface::ALL.into_iter().enumerate() {
            let left = body.min.x + index as f32 * (widest + GAP);
            let card = area(left, body.min.y, widest, INSET + height + below);
            let is_chosen = interface == self.interface;
            let (clicked, twice) = choice(ui, card, interface.name(), is_chosen);
            if clicked {
                self.interface = interface;
            }
            if twice {
                chosen = Some(interface);
            }
            let width = (height / PICTURE).floor();
            let place = area((card.center().x - width / 2.0).round(), card.min.y + INSET, width, height);
            let shape = if s.modern { Shape::Rounded(8) } else { Shape::Square };
            let key = ("interface", interface.name());
            pictures::paint(ui.painter(), place, key, shape, || pictures::decode(picture(interface)));
            let line = Stroke::new(1.0, s.line);
            ui.painter().rect_stroke(place, if s.modern { 8.0 } else { 0.0 }, line, StrokeKind::Outside);

            let row = area(card.min.x + INSET + 2.0, place.max.y + 12.0, widest - 2.0 * INSET - 4.0, NAME_ROW);
            mark(ui, pos2(row.min.x + 7.0, row.center().y), is_chosen);
            let name = row.with_min_x(row.min.x + 22.0);
            text::label(ui.painter(), name, Align2::LEFT_CENTER, interface.name(), NAME, s.text);
            text::paint_lines(ui, row.min.x, row.max.y + 4.0, &lines[index], SMALL, s.muted);
        }
        if self.next(ui, foot, "Continue") {
            chosen = Some(self.interface);
        }
        if let Some(interface) = chosen {
            core.act(move |app| app.choose_interface(interface));
        }
    }

    /// The button that goes on, at the right end of the last row.
    fn next(&self, ui: &mut Ui, foot: Rect, label: &str) -> bool {
        let button = button(label).font(Font::bold(11.0));
        if style().modern {
            let button = button.look(Look::Accent).radius(BUTTON / 2.0);
            return button.show(ui, foot.with_min_x(foot.max.x - 120.0)).clicked();
        }
        button.look(Look::Primary).show(ui, foot.with_min_x(foot.max.x - 138.0)).clicked()
    }

    /// The buttons at the left end of the last row. Returns the one that was clicked.
    fn others(&self, ui: &mut Ui, foot: Rect, labels: &[&str]) -> Option<usize> {
        let mut clicked = None;
        let mut left = foot.min.x;
        for (index, label) in labels.iter().enumerate() {
            let button: Button =
                if style().modern { button(label).look(Look::Clear).padding(15.0) } else { button(label) };
            let width = button.width(ui.painter());
            if button.show(ui, area(left, foot.min.y, width, foot.height())).clicked() {
                clicked = Some(index);
            }
            left += width + 10.0;
        }
        clicked
    }

    /// The buttons below the encryption methods.
    fn leave_methods(&mut self, core: &mut Core, ui: &mut Ui, foot: Rect) {
        match self.others(ui, foot, &["Back", "Choose Data Folder"]) {
            Some(0) => self.step = Step::Interface,
            Some(_) => core.act(App::choose_data_folder),
            None => {}
        }
        if !self.next(ui, foot, "Continue") {
            return;
        }
        match self.method {
            Method::Password => {
                self.step = Step::Password;
                self.opened = false;
                self.passwords = Default::default();
                self.error = "";
            }
            Method::Hardware => core.act(|app| app.set_up(Method::Hardware, None)),
            Method::None => {
                let text = "Your account data will be stored in plain text.\n\
                    Anyone with access to your files can read your cookies.\n\n\
                    Are you sure you want to continue without encryption?";
                core.open(Message::warn_and_ask("No Encryption", text, |app| app.set_up(Method::None, None)));
            }
        }
    }

    fn methods(&mut self, core: &mut Core, ui: &mut Ui, body: Rect, foot: Rect) {
        let mut y = body.min.y;
        for (method, name, about, _) in OPTIONS {
            let place = area(body.min.x, y, body.width(), 54.0);
            if choice(ui, place, name, method == self.method).0 {
                self.method = method;
            }
            let words = Rect::from_min_max(pos2(place.min.x + 17.0, y + 11.0), place.max);
            for (row, words_in_row, x) in [(0.0, name, 0.0), (16.0, about, 10.0)] {
                let place = area(words.min.x + x, words.min.y + row, words.width() - x, 16.0);
                let font = Font::regular(12.0);
                text::label(ui.painter(), place, Align2::LEFT_CENTER, words_in_row, font, style().text);
            }
            y += 54.0 + 10.0;
        }
        self.leave_methods(core, ui, foot);
    }

    fn modern_methods(&mut self, core: &mut Core, ui: &mut Ui, body: Rect, foot: Rect) {
        const HEIGHT: f32 = 68.0;
        let s = style();
        for (index, (method, name, about, icon)) in OPTIONS.into_iter().enumerate() {
            let card = area(body.min.x, body.min.y + index as f32 * (HEIGHT + 10.0), body.width(), HEIGHT);
            let is_chosen = method == self.method;
            if choice(ui, card, name, is_chosen).0 {
                self.method = method;
            }
            let center = pos2(card.min.x + 36.0, card.center().y);
            let color = if is_chosen { s.accent_text } else { s.muted };
            ui.painter().circle_filled(center, 19.0, color.gamma_multiply(0.14));
            icon.paint(ui.painter(), center - vec2(9.0, 9.0), 18.0, color);
            let words = Rect::from_min_max(pos2(card.min.x + 68.0, card.min.y), pos2(card.max.x - 44.0, card.max.y));
            for (label, font, color, y) in [(name, NAME, s.text, -18.0), (about, SMALL, s.muted, 2.0)] {
                let line = area(words.min.x, card.center().y + y, words.width(), 16.0);
                text::elided(ui.painter(), line, Align2::LEFT_CENTER, label, font, color, text::Elide::Right);
            }
            mark(ui, pos2(card.max.x - 24.0, card.center().y), is_chosen);
        }
        self.leave_methods(core, ui, foot);
    }

    /// One of the two password fields. Returns whether enter was pressed in it.
    fn password_field(&mut self, ui: &mut Ui, index: usize, place: Rect) -> bool {
        let hint = ["Password", "Confirm password"][index];
        let field = Field::new(hint, &mut self.passwords[index]).placeholder(hint).secret(true).font(font());
        let field = if style().modern { field.pill(Icon::Lock) } else { field };
        let response = field.focus(index == 0 && !self.opened).show(ui, place);
        response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
    }

    fn password(&mut self, core: &mut Core, ui: &mut Ui, body: Rect, foot: Rect) {
        let s = style();
        let line = |ui: &Ui, top: f32, height: f32, words: &str, font: Font, color: Color32| {
            let place = area(body.min.x, top, body.width(), height);
            text::label(ui.painter(), place, Align2::LEFT_CENTER, words, font, color);
        };
        let mut y = body.min.y;
        line(ui, y, 15.0, "IMPORTANT: There is NO password recovery.", FONT, s.note);
        line(ui, y + 15.0, 15.0, "A lost password means permanent data loss.", FONT, s.note);
        y += 30.0 + 10.0;
        let mut enter = false;
        for (index, caption) in CAPTIONS.into_iter().enumerate() {
            line(ui, y, 17.0, caption, FIELD_FONT, s.text);
            y += 27.0;
            enter |= self.password_field(ui, index, area(body.min.x, y, body.width(), 34.0));
            y += 44.0;
        }
        self.opened = true;
        line(ui, y, 15.0, self.error, FONT, s.error);
        self.leave_password(core, ui, foot, enter);
    }

    fn modern_password(&mut self, core: &mut Core, ui: &mut Ui, body: Rect, foot: Rect) {
        let s = style();
        let warning = body.with_max_y(body.min.y + 62.0);
        ui.painter().rect_filled(warning, 12.0, s.warning.gamma_multiply(0.12));
        let lines = [
            ("There is no password recovery", NAME, s.warning, -18.0),
            ("A lost password means that the saved accounts are lost as well.", SMALL, s.text, 2.0),
        ];
        for (words, font, color, y) in lines {
            let line = area(warning.min.x + 16.0, warning.center().y + y, warning.width() - 32.0, 16.0);
            text::elided(ui.painter(), line, Align2::LEFT_CENTER, words, font, color, text::Elide::Right);
        }
        let width = body.width().min(420.0);
        let mut y = warning.max.y + 16.0;
        let mut enter = false;
        for (index, caption) in ["Password (at least 8 characters)", "The same password again"].into_iter().enumerate()
        {
            let line = area(body.min.x, y, width, 16.0);
            text::label(ui.painter(), line, Align2::LEFT_CENTER, caption, SMALL, s.muted);
            enter |= self.password_field(ui, index, area(body.min.x, y + 22.0, width, 36.0));
            y += 70.0;
        }
        self.opened = true;
        text::label(ui.painter(), area(body.min.x, y, width, 16.0), Align2::LEFT_CENTER, self.error, SMALL, s.error);
        self.leave_password(core, ui, foot, enter);
    }

    /// The buttons below the password.
    fn leave_password(&mut self, core: &mut Core, ui: &mut Ui, foot: Rect, enter: bool) {
        if self.others(ui, foot, &["Back"]).is_some() {
            self.step = Step::Encryption;
        }
        if !(enter | self.next(ui, foot, "Confirm")) {
            return;
        }
        let [password, again] = &self.passwords;
        if password.chars().count() < 8 {
            self.error = "Password must be at least 8 characters.";
        } else if password != again {
            self.error = "Passwords do not match.";
        } else {
            let password = password.clone();
            core.act(move |app| app.set_up(Method::Password, Some(password)));
        }
    }
}

/// The name of a step in the classic interface. Returns the room below it.
fn classic_head(ui: &Ui, inside: Rect, title: &str, words: &str) -> Rect {
    let s = style();
    let mut y = inside.min.y;
    let line = area(inside.min.x, y, inside.width(), 19.0);
    text::label(ui.painter(), line, Align2::LEFT_CENTER, title, Font::bold(14.0), s.text);
    y += 19.0 + 14.0;
    let lines = text::wrap(ui.ctx(), words, FONT, inside.width());
    text::paint_lines(ui, inside.min.x, y, &lines, FONT, s.muted);
    y += lines.len() as f32 * 15.0 + 14.0;
    ui.painter().rect_filled(area(inside.min.x, y + 1.0, inside.width(), 1.0), 0.0, s.line);
    inside.with_min_y(y + 3.0 + 14.0)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::ui::headless::{Stage, testing};
    use crate::ui::pages::Page;
    use crate::ui::window::WindowKey;

    /// The middle of the second card and of the button that goes on.
    fn second_and_next(stage: &Stage) -> [(f32, f32); 2] {
        let (width, height) = stage.windows[&WindowKey::Main].image().dimensions();
        [(width as f32 - 160.0, 200.0), (width as f32 - 90.0, height as f32 - 50.0)]
    }

    fn start(folder: &Path) -> Stage {
        let mut stage = testing::stage(folder);
        stage.settle();
        stage
    }

    #[test]
    fn the_first_start_asks_for_the_interface_and_the_encryption() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = start(folder.path());
        assert_eq!((stage.app.main.page(), stage.app.pages.setup.step), (Page::Setup, Step::Interface));
        assert!(!style().modern);
        let [second, next] = second_and_next(&stage);
        stage.click(second);
        assert_eq!(stage.app.pages.setup.interface, Interface::Modern);
        assert!(!style().modern, "only a button changes something");
        stage.click(next);
        assert!(style().modern);
        assert_eq!(stage.app.pages.setup.step, Step::Encryption);

        // Back to the pictures and on again without another choice.
        stage.click((260.0, second_and_next(&stage)[1].1));
        assert_eq!(stage.app.pages.setup.step, Step::Interface);
        let next = second_and_next(&stage)[1];
        stage.click(next);
        stage.click(next);
        assert_eq!(stage.app.pages.setup.step, Step::Password);
        stage.click(next);
        assert_eq!(stage.app.pages.setup.error, "Password must be at least 8 characters.");
        stage.app.pages.setup.passwords = ["12345678".into(), "12345678".into()];
        stage.click(next);
        assert!(stage.wait(|app| app.main.page() == Page::Accounts));
        assert_eq!(stage.app.core.store.encryption_method(), Method::Password);
        assert!(!is_needed(&stage.app.core));
    }

    #[test]
    fn the_password_can_be_set_with_the_keyboard_alone() {
        use egui::{Event, Key, Modifiers};

        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = start(folder.path());
            stage.app.set_interface(interface);
            stage.app.pages.setup.step = Step::Password;
            stage.settle();
            let mut press = |key| {
                let modifiers = Modifiers::NONE;
                for pressed in [true, false] {
                    let event = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                    stage.frame(WindowKey::Main, &[event]);
                }
                if key != Key::Enter {
                    stage.frame(WindowKey::Main, &[Event::Text("12345678".into())]);
                }
                stage.app.pages.setup.passwords.clone()
            };
            // The first field already has the keyboard.
            assert_eq!(press(Key::F1), ["12345678", ""]);
            assert_eq!(press(Key::Tab), ["12345678", "12345678"]);
            press(Key::Enter);
            assert!(stage.wait(|app| !app.core.encrypting));
            assert_eq!(stage.app.core.store.encryption_method(), Method::Password, "{}", interface.name());
            assert_eq!(stage.app.main.page(), Page::Accounts);
        }
    }

    #[test]
    fn who_never_chose_an_interface_is_asked_once() {
        let folder = tempfile::tempdir().unwrap();
        let stage = start(folder.path());
        stage.app.core.store.switch_encryption(Method::None, None).unwrap();
        drop(stage);
        let mut stage = start(folder.path());
        assert_eq!(stage.app.main.page(), Page::Setup);
        let [_, next] = second_and_next(&stage);
        stage.click(next);
        // There is nothing else to ask for.
        assert_eq!(stage.app.main.page(), Page::Accounts);
        assert_eq!(stage.app.core.settings.text(Interface::SETTING), "Classic");
        drop(stage);
        assert_eq!(start(folder.path()).app.main.page(), Page::Accounts);
    }

    #[test]
    fn unreadable_settings_do_not_ask_again() {
        let folder = tempfile::tempdir().unwrap();
        start(folder.path()).app.core.store.switch_encryption(Method::None, None).unwrap();
        // Reading a folder fails like reading a file that another program has open.
        let file = folder.path().join("ui_settings.json");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).unwrap();
        assert_eq!(start(folder.path()).app.main.page(), Page::Accounts);
    }

    #[test]
    fn the_pictures_have_the_expected_shape() {
        for interface in Interface::ALL {
            let picture = pictures::decode(picture(interface)).unwrap();
            let shape = picture.height() as f32 / picture.width() as f32;
            assert!((shape - PICTURE).abs() < 0.002, "{}: {shape}", interface.name());
        }
    }
}
