//! The frame of dialogs in the modern interface. They have none from Windows: their name, the
//! button that closes them and the panel look like the ones of the main window.

use egui::{Align2, Context, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand, pos2, vec2};

use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::modern::SMALL;
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Look, area, button};

/// Room around the panel.
const GAP: f32 = 6.0;
/// From the edge of the window to its contents.
pub const SIDE: f32 = 24.0;
/// Height of the name of the window, it can be moved with it.
pub const HEAD: f32 = 58.0;
/// Height of the buttons with the room around them.
const FOOT: f32 = 72.0;
const TITLE: Font = Font::bold(17.0);
pub const BUTTON: f32 = 34.0;

/// Size of a window that has this much room for its contents.
pub fn size(width: f32, height: f32) -> Vec2 {
    vec2(width + 2.0 * SIDE, HEAD + height + FOOT)
}

/// How wide the contents have to be, so the name of the window is not shortened.
pub fn title_width(ctx: &Context, title: &str) -> f32 {
    text::text_width(ctx, title, TITLE) + 44.0
}

/// The room between the name of the window and its buttons.
pub fn body(ui: &Ui) -> Rect {
    let window = ui.max_rect();
    Rect::from_min_max(window.min + vec2(SIDE, HEAD), window.max - vec2(SIDE, FOOT))
}

/// The row of the buttons.
pub fn foot(ui: &Ui) -> Rect {
    let window = ui.max_rect();
    area(window.min.x + SIDE, window.max.y - SIDE - BUTTON, window.width() - 2.0 * SIDE, BUTTON)
}

/// Paints the window without its contents. Returns whether the user wants to close it.
pub fn frame(ui: &mut Ui, title: &str) -> bool {
    let s = style();
    let window = ui.max_rect();
    ui.painter().rect(window, 0.0, s.bg, Stroke::new(1.0, s.line), StrokeKind::Inside);
    ui.painter().rect(window.shrink(GAP), 12.0, s.panel, Stroke::new(1.0, s.line), StrokeKind::Inside);

    let head = window.with_max_y(window.min.y + HEAD - 10.0);
    if ui.interact(head, ui.scope_id().with("head"), Sense::DRAG).drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let close = area(window.max.x - 18.0 - 30.0, window.min.y + 18.0, 30.0, 28.0);
    let name =
        Rect::from_min_max(pos2(window.min.x + SIDE, window.min.y + 18.0), pos2(close.min.x - 10.0, close.max.y));
    text::elided(ui.painter(), name, Align2::LEFT_CENTER, title, TITLE, s.text, Elide::Right);
    let cross = button("").id("close window").icon(Icon::Close).look(Look::Close).radius(14.0).no_focus_ring();
    cross.show(ui, close).clicked()
}

/// Height of an explanation with the room below it.
pub fn about_height(ctx: &Context, words: &str, width: f32) -> f32 {
    text::wrap(ctx, words, SMALL, width).len() as f32 * SMALL.line_height() + 14.0
}

/// Explains something at the top of `rect`. Returns the room below it.
pub fn about(ui: &Ui, rect: Rect, words: &str) -> Rect {
    let lines = text::wrap(ui.ctx(), words, SMALL, rect.width());
    text::paint_lines(ui, rect.min.x, rect.min.y, &lines, SMALL, style().muted);
    rect.with_min_y(rect.min.y + about_height(ui.ctx(), words, rect.width()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use egui::{Event, Key, Modifiers, PointerButton};

    use super::super::*;
    use super::{BUTTON, SIDE, SMALL, about_height};
    use crate::core::Failure;
    use crate::core::language::{self, Language};
    use crate::features::auto_rejoin::Config;
    use crate::features::games::Game;
    use crate::features::headless::auto_hide;
    use crate::features::same_server::{Doing, Progress, Stage as Way};
    use crate::features::updater::Release;
    use crate::theme::Rgb;
    use crate::ui::app::App;
    use crate::ui::headless::{Stage, testing};
    use crate::ui::host::Shell;
    use crate::ui::pages::Page;
    use crate::ui::pages::settings::Section;
    use crate::ui::style::Interface;
    use crate::ui::window::WindowNews;

    fn stage(folder: &Path) -> Stage {
        let mut stage = testing::stage(folder);
        stage.app.set_interface(Interface::Modern);
        stage.settle();
        stage
    }

    fn open(stage: &mut Stage, open: impl FnOnce(&mut App) + 'static) -> WindowKey {
        stage.app.core.act(open);
        stage.app.run_actions();
        stage.settle();
        let dialog = stage.dialog();
        assert_ne!(dialog, WindowKey::Main);
        dialog
    }

    fn type_key(stage: &mut Stage, window: WindowKey, key: Key) {
        let event =
            |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        stage.frame(window, &[event(true)]);
        stage.frame(window, &[event(false)]);
        stage.settle();
    }

    fn all() -> Vec<fn(&mut App)> {
        vec![
            |app| app.core.open(ImportCookies::default()),
            |app| app.core.open(ImportPasswords::default()),
            |app| app.core.open(Javascript::default()),
            |app| app.core.open(Note::new("A", "Main".into(), |_, _| {})),
            |app| app.core.open(Message::error("Error", "Something did not work. ".repeat(20))),
            |app| app.core.open(Message::failure(&Failure::new("CODE", "Title", "Text").detail("Details"))),
            |app| app.core.open(Input::new("New Group", "Group name:", "", |_, _| {})),
            |app| app.core.open(Choice::new("Title", "Text", vec!["1".into(), "2".into()], 0, |_, _| {})),
            |app| app.core.open(ColorPicker::new("Accent", Rgb(1, 2, 3), |_, _| {})),
            |app| app.core.open(Update::new(Release { version: "9.0.0".into(), notes: "- New".into() })),
            App::ask_for_auto_hide,
            App::ask_for_anti_afk_accounts,
            App::ask_for_rejoin_accounts,
            |app| app.core.open(RejoinSetup::edit("A", &Config::default())),
            |app| {
                let dialog = GamesSelector::new(&mut app.core);
                app.core.open(dialog);
            },
            |app| app.core.open(AddFavorite::default()),
            |app| app.ask_to_rename_favorite(Game { name: "A".into(), ..Game::default() }),
            |app| {
                let dialog = PrivateServers::new(&app.core, Some("A"));
                app.core.open(dialog);
            },
            |app| app.core.open(BitwardenLogins::new(Vec::new())),
            App::open_schedule,
            |app| app.core.open(Friends::with("A", Vec::new())),
            |app| {
                let accounts = vec![("A".into(), Way::Together), ("B".into(), Way::Loading)];
                app.core.same_server.show(Progress { accounts, attempt: 1, tries: 4, doing: Doing::Checking });
                app.show_same_server();
            },
        ]
    }

    #[test]
    fn every_window_has_the_frame_and_closes() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        for (index, dialog) in all().into_iter().enumerate() {
            let window = open(&mut stage, dialog);
            let specs = stage.app.windows(&stage.windows[&window].ctx);
            let spec = specs.iter().find(|spec| spec.key == window).unwrap();
            assert!(!spec.framed, "{}", spec.title);
            let (least, resizable) = (spec.min_size, spec.resizable);
            assert_eq!(least.is_some(), resizable);
            // Windows can give it less than it asked for.
            for size in least.into_iter().chain([vec2(1.0, 1.0)]).filter(|_| resizable) {
                stage.app.news(window, WindowNews::Resized(size));
                stage.settle();
            }
            if index % 2 == 0 {
                type_key(&mut stage, window, Key::Escape);
            } else {
                let width = stage.windows[&window].image().width() as f32;
                stage.press(window, (width - 33.0, 32.0), PointerButton::Primary);
            }
            // A message about the missing internet can be open instead.
            assert!(!stage.windows.contains_key(&window), "dialog {index} is still open");
        }
        // The classic interface has the frame of Windows.
        stage.app.set_interface(Interface::Classic);
        let window = open(&mut stage, all()[0]);
        let specs = stage.app.windows(&stage.windows[&window].ctx);
        assert!(specs.iter().any(|spec| spec.key == window && spec.framed));
    }

    /// Names and things that are called the same in every language.
    const SAME: &[&str] = &[
        " FPS",
        " ms",
        "A",
        "B",
        "C",
        "ACTIVE",
        "Bloxstrap",
        "Chromium",
        "Code",
        "Details",
        "English",
        "FPS",
        "Fishstrap",
        "Froststrap",
        "Google Chrome",
        "HANDLE64",
        "Handle64",
        "Handle64:",
        "Main",
        "Sysinternals Handle64",
        "Title",
        "Ctrl+Shift+A",
        "Microsoft Edge",
        "Modern",
        "Mozilla Firefox",
        "Roblox",
        "Roblox Account Manager",
        "Türkçe",
    ];

    #[test]
    fn everything_is_there_in_turkish() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        stage.app.core.settings.save("language", "tr").unwrap();
        stage.app.set_language(Language::Turkish);
        language::collect_missing();
        for interface in Interface::ALL {
            stage.app.set_interface(interface);
            for page in [
                Page::Accounts,
                Page::AutoRejoin,
                Page::AntiAfk,
                Page::MultiRoblox,
                Page::Headless,
                Page::Clients,
                Page::Console,
            ] {
                stage.app.open_page(page);
                stage.settle();
            }
            stage.app.open_page(Page::Settings);
            for section in Section::ALL {
                stage.app.pages.settings.open(section);
                stage.settle();
                stage.scroll((600.0, 300.0), -500.0);
            }
            for dialog in all() {
                let window = open(&mut stage, dialog);
                stage.app.news(window, WindowNews::CloseRequested);
                stage.settle();
            }
        }
        let mut missing = language::missing();
        // Examples, paths, and numbers with a unit.
        let is_own = |text: &str| {
            SAME.contains(&text)
                || ["/", "C:\\", "_|", "Something did not work."].iter().any(|start| text.starts_with(start))
                || text.starts_with(|first: char| first.is_ascii_digit())
                || text.contains('#')
        };
        missing.retain(|text| !is_own(text));
        language::set(Language::English);
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn enter_waits_until_something_is_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        let window = open(&mut stage, App::ask_for_auto_hide);
        type_key(&mut stage, window, Key::Enter);
        assert_eq!(stage.dialog(), window);
        // The second account, there are no groups above the list.
        let first = 58.0 + about_height(&stage.windows[&window].ctx, "One line", 300.0) + SMALL.line_height();
        stage.press(window, (100.0, first + 46.0 + 20.0), PointerButton::Primary);
        type_key(&mut stage, window, Key::Enter);
        assert!(!stage.windows.contains_key(&window));
        assert_eq!(auto_hide(&stage.app.core.settings), ["B"]);
    }

    #[test]
    fn the_main_button_is_at_the_right_end() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        for (from_right, answer) in [(60.0, Some(true)), (140.0, Some(false)), (220.0, None)] {
            let window = open(&mut stage, |app| {
                let question = Message::yes_no_cancel("Title", "Text", |app, yes| app.core.save_setting("yes", yes));
                app.core.open(question);
            });
            let size = stage.windows[&window].image().dimensions();
            let at = (size.0 as f32 - from_right, size.1 as f32 - SIDE - BUTTON / 2.0);
            stage.press(window, at, PointerButton::Primary);
            assert_eq!(stage.dialog(), WindowKey::Main);
            assert_eq!(stage.app.core.settings.get("yes").and_then(|yes| yes.as_bool()), answer);
            let _ = stage.app.core.settings.remove("yes");
        }
    }
}
