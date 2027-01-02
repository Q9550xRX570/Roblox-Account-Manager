//! The accounts in the modern interface: cards, and the bar that starts them.

use egui::{Align2, Color32, CursorIcon, Key, Rect, Sense, Ui, pos2, vec2};

use super::{AccountsPage, JoinMode, Row};
use crate::accounts::encryption::Method;
use crate::features::activity::Usage;
use crate::features::games::Game;
use crate::ui::account_row::paint_avatar;
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::modern::{self, FromRight, NAME, SMALL, several};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Field, Look, Menu, SplitButton, area, button, clipped, combo_field, tick, tip};

impl AccountsPage {
    /// The whole page, below its name.
    pub(super) fn cards(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let encryption = match core.store.encryption_method() {
            Method::Hardware => "hardware encrypted",
            Method::Password => "password encrypted",
            Method::None => "not encrypted",
        };
        let about = format!("{}, {encryption}", several(core.store.accounts().len(), "account"));
        let body = modern::about(ui, rect, &about);

        let field = Field::new("search", &mut self.search)
            .placeholder("Search (Ctrl+F)")
            .pill(Icon::Search)
            .font(Font::regular(12.0))
            .clear_button()
            .focus(self.focus_search)
            .select_all(self.focus_search);
        self.focus_search = false;
        let response = field.show(ui, FromRight::head(ui, rect).place(220.0));
        self.clear_with_escape(ui, &response);

        let mut row = FromRight::new(body.with_max_y(body.min.y + 32.0));
        let add = SplitButton { text: "Add Account", icon: Icon::Plus, primary: false, tip: "" };
        let spot = row.place(138.0);
        let pressed = add.show(ui, spot);
        if pressed.clicked {
            core.act(|app| app.add_account(String::new()));
        }
        if pressed.menu.is_some() {
            core.open_menu_for(spot, Self::import_menu());
        }
        let small = |icon, tip| button("").icon(icon).tip(tip);
        if small(Icon::Trash, "Remove the selected accounts").id("remove").show(ui, row.place(32.0)).clicked() {
            core.act(App::ask_to_remove_accounts);
        }
        if small(Icon::Pencil, "Edit the note of the selected account").id("note").show(ui, row.place(32.0)).clicked() {
            core.act(App::ask_for_note);
        }
        if small(Icon::Refresh, "Refresh the list").id("refresh").show(ui, row.place(32.0)).clicked() {
            self.rows_key = None;
            core.act(App::refresh_accounts);
        }
        let several =
            button("Multi-Select").icon(Icon::Check).font(Font::regular(12.0)).padding(10.0).tip(super::TICK_TIP);
        let several = if self.ticking { several.look(Look::Accent).radius(16.0) } else { several };
        let place = row.place(several.width(ui.painter()));
        if several.show(ui, place).clicked() {
            self.ticking = !self.ticking;
        }
        let tabs = row.rest();
        self.group_tabs(core, ui, tabs.with_max_x(tabs.max.x - 4.0));
        self.list(core, ui, modern::with_scroll_bar(body.with_min_y(body.min.y + 46.0)));
    }

    /// The selected accounts, the game and the button that starts it.
    pub fn launch_bar(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        self.update_rows(core);
        clipped(ui, "launch bar", rect, |ui| {
            let inner = rect.shrink2(vec2(16.0, 0.0));
            let middle = inner.center().y;
            let mut end = inner.max.x;
            let mut place = |width: f32| {
                end -= width + 10.0;
                area(end + 10.0, middle - 18.0, width, 36.0)
            };
            let mode = JoinMode::load(&core.settings);
            let label = if mode == JoinMode::Place { "Join" } else { mode.label(core) };
            // The symbol, the arrow and the room around them.
            let join = place((text::width(ui.painter(), label, Font::bold(12.0)).ceil() + 60.0).max(118.0));
            let server = place((inner.width() * 0.24).min(230.0));
            if mode == JoinMode::User {
                self.selected_accounts(core, ui, inner.with_max_x(end - 6.0));
                self.user_field(core, ui, server);
                return self.join_button(core, ui, join, mode, label);
            }
            let game = place((inner.width() * 0.21).min(190.0) + 20.0);
            self.selected_accounts(core, ui, inner.with_max_x(end - 6.0));
            self.game_field(core, ui, game);
            self.server_field(core, ui, server);
            self.watch_inputs(core);
            self.join_button(core, ui, join, mode, label);
        });
    }

    fn join_button(&self, core: &mut Core, ui: &mut Ui, rect: Rect, mode: JoinMode, label: &str) {
        let pressed = SplitButton { text: label, icon: Icon::Play, primary: true, tip: "" }.show(ui, rect);
        if pressed.clicked {
            core.act(move |app| app.join_with(mode));
        }
        if pressed.menu.is_some() {
            let mut menu = Self::join_menu(core);
            menu.line();
            menu.add("Launch Roblox Home", Box::new(App::launch_home));
            menu.add("Launch Browser Home", Box::new(App::launch_browser_home));
            core.open_menu_for(rect, menu);
        }
    }

    fn user_field(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let field = Field::new("user", &mut self.user)
            .placeholder("Username")
            .pill(Icon::Accounts)
            .font(Font::regular(12.0))
            .reserve(38.0);
        field.show(ui, rect);
        super::friends_button(core, ui, pos2(rect.max.x - 42.0, rect.center().y - 7.0));
        if combo_field(ui, "users", rect.with_max_x(rect.max.x - 4.0)) {
            core.open_menu_for(rect, Self::users_menu(core));
        }
    }

    fn game_field(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let field = Field::new("place", &mut self.place_id)
            .placeholder("Place ID")
            .pill(Icon::Game)
            .font(Font::regular(12.0))
            .reserve(58.0);
        field.show(ui, rect);
        let search = area(rect.max.x - 46.0, rect.center().y - 11.0, 22.0, 22.0);
        let response = ui.interact(search, ui.scope_id().with("games"), Sense::click());
        let s = style();
        let color = if response.hovered() { s.text } else { s.muted };
        Icon::Search.paint(ui.painter(), search.min + vec2(4.0, 4.0), 14.0, color);
        tip(ui, &response, "Games Selector");
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            core.act(App::open_games_selector);
        }
        if self.heart(core, ui, search.min + vec2(-17.0, 4.0)) {
            core.open_menu_for(rect, self.favorites_menu(core));
        }
        if combo_field(ui, "recent", rect.with_max_x(rect.max.x - 4.0)) {
            self.update_recent(core);
            core.open_menu_for(rect, recent_menu(&self.recent));
        }
    }

    fn server_field(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let field = Field::new("server", &mut self.private_server)
            .placeholder("Private server (optional)")
            .pill(Icon::Lock)
            .font(Font::regular(12.0))
            .reserve(16.0);
        field.show(ui, rect);
        if combo_field(ui, "server", rect.with_max_x(rect.max.x - 4.0)) {
            let mut menu: Menu<Action> = Menu::default();
            menu.add("Private Server Manager", Box::new(App::open_private_servers));
            core.open_menu_for(rect, menu);
        }
    }

    fn selected_accounts(&self, core: &Core, ui: &Ui, rect: Rect) {
        const PICTURE: f32 = 38.0;
        const STEP: f32 = 22.0;
        let s = style();
        let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(rect));
        let chosen: Vec<&Row> =
            self.selected.iter().filter_map(|name| self.rows.iter().find(|row| row.name == *name)).collect();
        let first = area(rect.min.x, rect.center().y - PICTURE / 2.0, PICTURE, PICTURE);
        let pictures = chosen.len().min(3);
        for (index, row) in chosen.iter().take(pictures).enumerate().rev() {
            let picture = first.translate(vec2(index as f32 * STEP, 0.0));
            if index > 0 || pictures > 1 {
                painter.circle_filled(picture.center(), PICTURE / 2.0 + 2.0, s.solid_panel);
            }
            paint_avatar(core, &painter, picture, &row.user_id);
        }
        if chosen.is_empty() {
            painter.circle_filled(first.center(), PICTURE / 2.0, s.select);
            Icon::Accounts.paint(&painter, first.center() - vec2(8.0, 8.0), 16.0, s.muted);
        }
        let left = first.max.x + pictures.saturating_sub(1) as f32 * STEP + 12.0;
        let title = match chosen.as_slice() {
            [] => "No account selected".to_owned(),
            [row] => row.name.clone(),
            rows => format!("{} accounts selected", rows.len()),
        };
        let joins_user = JoinMode::load(&core.settings) == JoinMode::User;
        let known = self.current_game(core);
        let game = match (known.is_empty(), self.place_id.trim()) {
            _ if joins_user && self.user.trim().is_empty() => "Choose a user to join".to_owned(),
            _ if joins_user => format!("Joins {}", self.user.trim()),
            (false, _) => known,
            (true, "") => "Choose a game to join".to_owned(),
            (true, place) => format!("Place {place}"),
        };
        let middle = rect.center().y;
        for (label, font, color, y) in [(title, NAME, s.text, middle - 17.0), (game, SMALL, s.muted, middle + 1.0)] {
            let line = Rect::from_min_max(pos2(left, y), pos2(rect.max.x, y + 16.0));
            text::elided(&painter, line, Align2::LEFT_CENTER, &label, font, color, Elide::Right);
        }
    }
}

/// Fills in a game that was joined before.
fn recent_menu(games: &[Game]) -> Menu<Action> {
    let mut menu: Menu<Action> = Menu::default();
    let mut remove: Menu<Action> = Menu::default();
    for game in games {
        let label = game.label();
        let picked = game.clone();
        let pick = move |app: &mut App| app.pages.accounts.set_game(&picked.place_id, &picked.private_server);
        menu.add(label.clone(), Box::new(pick)).name();
        let removed = game.clone();
        remove.add(label, Box::new(move |app: &mut App| app.delete_recent_game(&removed))).name();
    }
    if games.is_empty() {
        menu.add("No recent games", Box::new(|_: &mut App| {})).enabled(false);
    } else {
        menu.line();
        menu.sub("Remove from Recent Games", remove);
    }
    menu
}

pub(super) fn paint_card(
    core: &Core,
    ui: &Ui,
    rect: Rect,
    row: &Row,
    selected: bool,
    several: bool,
    usage: Option<&Usage>,
) {
    let s = style();
    let response = ui.interact(rect, ui.scope_id().with(("card", &row.name)), Sense::hover());
    ui.painter().add(modern::card(rect, selected, response.contains_pointer()));
    let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(rect.shrink(1.0)));

    let picture = area(rect.min.x + 11.0, rect.center().y - 19.0, 38.0, 38.0);
    paint_avatar(core, &painter, picture, &row.user_id);
    let light = match (usage, row.flagged) {
        (Some(_), _) => Some(s.success),
        (None, true) => Some(s.warning),
        _ => None,
    };
    if let Some(color) = light {
        let at = picture.max - vec2(5.0, 5.0);
        painter.circle_filled(at, 7.0, s.solid_input);
        painter.circle_filled(at, 5.0, color);
    }

    let (label, color): (String, Color32) = match usage {
        Some(usage) => (format!("In game, {:.0} MB, {:.1}%", usage.ram_mb, usage.cpu_percent), s.success),
        None if row.flagged => ("Cookie is not valid".into(), s.warning),
        None if !row.note.is_empty() => (row.note.clone(), s.note),
        None => (row.group.clone(), s.muted),
    };
    let badge = row.badge(core);
    let badge_width = if badge.is_some() { 20.0 } else { 0.0 };
    let left = picture.max.x + 11.0;
    let right = rect.max.x - if several { 34.0 } else { 10.0 };
    if several {
        tick(&painter, pos2(rect.max.x - 20.0, rect.center().y), selected);
    }
    // Without a second line the name is in the middle.
    let top = rect.center().y - if label.is_empty() { 8.0 } else { 17.0 };
    let line = Rect::from_min_max(pos2(left, top), pos2(right - badge_width, top + 16.0));
    let shown = text::verbatim(|| {
        text::elided(&painter, line, Align2::LEFT_CENTER, &row.name, NAME, s.text, Elide::Right)
    });
    if let Some((icon, _)) = badge {
        icon.paint(&painter, pos2(shown.max.x + 6.0, top + 1.0), 14.0, Color32::WHITE);
    }
    let line = Rect::from_min_max(pos2(left, top + 18.0), pos2(right, top + 34.0));
    text::elided(&painter, line, Align2::LEFT_CENTER, &label, SMALL, color, Elide::Right);
    tip(ui, &response, &core.cookie_status(&row.name, row.flagged));
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2};

    use super::*;
    use crate::ui::headless::{Stage, testing};
    use crate::ui::pages::Page;
    use crate::ui::style::Interface;
    use crate::ui::window::WindowKey;

    /// The middle of the first card, for a window that is 1000 x 620.
    const FIRST: Pos2 = pos2(360.0, 163.0);
    const NEXT: f32 = 244.0;

    fn stage(folder: &std::path::Path) -> Stage {
        let mut stage = testing::stage(folder);
        stage.app.set_interface(Interface::Modern);
        stage.app.open_page(Page::Accounts);
        stage.settle();
        stage
    }

    fn selected(stage: &mut Stage) -> Vec<String> {
        stage.app.pages.accounts.selection(&stage.app.core)
    }

    fn key(stage: &mut Stage, key: Key) {
        let event =
            |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        stage.frame(WindowKey::Main, &[event(true)]);
        stage.frame(WindowKey::Main, &[event(false)]);
        stage.settle();
    }

    fn drag(stage: &mut Stage, from: Pos2, to: Pos2) {
        let button = |pos, pressed| {
            let button = PointerButton::Primary;
            Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
        };
        stage.frame(WindowKey::Main, &[Event::PointerMoved(from)]);
        stage.frame(WindowKey::Main, &[button(from, true)]);
        for at in [from + vec2(20.0, 0.0), to] {
            stage.frame(WindowKey::Main, &[Event::PointerMoved(at)]);
        }
        stage.frame(WindowKey::Main, &[button(to, false)]);
        stage.settle();
    }

    #[test]
    fn cards_are_selected_with_the_mouse_and_the_keyboard() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        assert_eq!(selected(&mut stage), ["A"]);
        stage.click(FIRST + vec2(NEXT, 0.0));
        assert_eq!(selected(&mut stage), ["B"]);
        key(&mut stage, Key::ArrowRight);
        assert_eq!(selected(&mut stage), ["C"]);
        // There is no other row.
        for (pressed, name) in [(Key::ArrowUp, "C"), (Key::ArrowLeft, "B"), (Key::Home, "A"), (Key::End, "C")] {
            key(&mut stage, pressed);
            assert_eq!(selected(&mut stage), [name], "{pressed:?}");
        }
        // The other pages keep the selection for the bar.
        stage.click((100.0, 120.0));
        assert_eq!(stage.app.main.page(), Page::AutoRejoin);
        assert_eq!(selected(&mut stage), ["C"]);
    }

    #[test]
    fn escape_empties_the_search() {
        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = stage(folder.path());
            stage.app.set_interface(interface);
            let modifiers = Modifiers::COMMAND;
            let find = Event::Key { key: Key::F, physical_key: None, pressed: true, repeat: false, modifiers };
            stage.frame(WindowKey::Main, &[find]);
            stage.settle();
            for name in ["B", "C"] {
                stage.frame(WindowKey::Main, &[Event::Text(name.into())]);
                assert_eq!(selected(&mut stage), [name]);
                key(&mut stage, Key::Escape);
                assert_eq!(stage.app.pages.accounts.search, "");
            }
        }
    }

    #[test]
    fn cards_can_be_moved() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        drag(&mut stage, FIRST, FIRST + vec2(2.0 * NEXT + 80.0, 0.0));
        let names = |stage: &Stage| -> Vec<String> {
            stage.app.core.store.accounts().into_iter().map(|account| account.username).collect()
        };
        assert!(stage.wait(|app| app.core.store.accounts()[0].username == "B"));
        assert_eq!(names(&stage), ["B", "C", "A"]);
    }

    #[test]
    fn only_the_head_moves_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        let mut moves = |from: Pos2| {
            drag(&mut stage, from, from + vec2(30.0, 60.0));
            let commands = std::mem::take(&mut stage.windows.get_mut(&WindowKey::Main).unwrap().commands);
            commands.contains(&egui::ViewportCommand::StartDrag)
        };
        for from in [pos2(500.0, 30.0), pos2(150.0, 30.0), pos2(500.0, 3.0)] {
            assert!(moves(from), "{from}");
        }
        // Cards, the room below them, the menu and the bar.
        for from in [FIRST, pos2(500.0, 450.0), pos2(100.0, 200.0), pos2(300.0, 578.0)] {
            assert!(!moves(from), "{from}");
        }
    }

    #[test]
    fn a_game_is_picked_from_the_recent_ones() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        stage.app.core.recent.add("123", "Some Game", "code", 10).unwrap();
        stage.click((594.0, 578.0));
        assert!(stage.app.core.menu_is_open());
        // Above the bar: one game, a line and the menu that removes games.
        stage.click((460.0, 560.0 - 3.0 - 23.0 - 5.0 - 12.0));
        assert!(!stage.app.core.menu_is_open());
        assert_eq!(stage.app.pages.accounts.place_id, "123");
        assert_eq!(stage.app.pages.accounts.private_server, "code");
    }

    #[test]
    fn the_heart_has_the_favorites() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        let game = |place_id: &str, name: &str, custom_name: &str| Game {
            place_id: place_id.into(),
            name: name.into(),
            custom_name: custom_name.into(),
            ..Game::default()
        };
        stage.app.core.recent.add("123", "Some Game", "", 10).unwrap();
        stage.app.core.favorites.add(game("123", "Some Game", "My farm")).unwrap();
        stage.click((554.0, 578.0));
        assert!(stage.app.core.menu_is_open());
        // Above the bar: one game, a line and two entries.
        stage.click((460.0, 560.0 - 3.0 - 2.0 * 23.0 - 5.0 - 12.0));
        assert!(!stage.app.core.menu_is_open());
        let page = &mut stage.app.pages.accounts;
        assert_eq!(page.place_id, "123");
        // The own name is everywhere, also when the one of Roblox arrives.
        page.set_game_name(&("123".into(), String::new()), Some("Some Game"));
        assert_eq!(page.current_game(&stage.app.core), "Current: My farm");
        page.update_recent(&stage.app.core);
        assert_eq!(page.recent[0].title(), "My farm");
        stage.app.core.favorites.rename("123", "", "").unwrap();
        let page = &mut stage.app.pages.accounts;
        page.update_recent(&stage.app.core);
        assert_eq!(page.recent[0].title(), "Some Game");
    }

    #[test]
    fn the_menu_decides_what_the_join_button_does() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        let mode = |stage: &Stage| JoinMode::load(&stage.app.core.settings);
        assert_eq!(mode(&stage), JoinMode::Place);
        stage.click((964.0, 578.0));
        // Above the bar: two entries, a line, the presets, a line and the five ways to join.
        stage.click((900.0, 397.0));
        assert!(!stage.app.core.menu_is_open());
        assert_eq!(mode(&stage), JoinMode::User);
        assert!(stage.titles().is_empty(), "picking does not join yet");
        stage.click((900.0, 578.0));
        assert_eq!(stage.titles(), ["Missing Username"]);
    }

    #[test]
    fn badges_of_memberships_can_be_hidden() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        let add = |name: &str, plus: bool, premium: bool| {
            let record = serde_json::json!({"roblox_plus": plus, "roblox_premium": premium});
            stage.app.core.store.insert(name, record.as_object().unwrap().clone(), false).unwrap();
        };
        add("Plus", true, false);
        add("Premium", false, true);
        add("Both", true, true);
        stage.settle();
        let badges = |stage: &Stage| {
            let rows = stage.app.pages.accounts.rows.iter();
            let badge = |row: &Row| row.badge(&stage.app.core).map_or("", |(_, name)| name);
            rows.map(badge).filter(|name| !name.is_empty()).collect::<Vec<_>>()
        };
        assert_eq!(badges(&stage), ["Roblox Plus", "Roblox Premium", "Roblox Plus"]);
        stage.app.core.save_setting("show_premium_badge", false);
        assert_eq!(badges(&stage), ["Roblox Plus", "Roblox Plus"]);
        stage.app.core.save_setting("show_plus_badge", false);
        assert!(badges(&stage).is_empty());
    }

    #[test]
    fn the_window_can_fill_the_screen() {
        use crate::ui::host::Shell;
        use crate::ui::window::{WindowNews, WindowRequest};
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        // Between the two other buttons of the window.
        stage.app.requests();
        stage.click((931.0, 34.0));
        assert_eq!(stage.app.requests(), [(WindowKey::Main, WindowRequest::ToggleMaximized)]);
        for news in [WindowNews::Maximized(true), WindowNews::Resized(vec2(1920.0, 1040.0))] {
            stage.app.news(WindowKey::Main, news);
        }
        stage.settle();
        std::thread::sleep(std::time::Duration::from_millis(450));
        stage.settle();
        assert_eq!(stage.app.core.settings.get("modern_window_size"), None, "this size is not for the next start");
    }

    #[test]
    fn the_button_says_that_the_servers_are_measured() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        stage.app.core.save_setting(JoinMode::SETTING, "nearest_server");
        stage.app.pages.accounts.place_id = "1".into();
        stage.settle();
        stage.click((900.0, 578.0));
        // There is no internet in a test, so it ends with an explanation and nothing is launched.
        assert!(stage.wait(|app| !app.core.launcher.is_searching()));
        for _ in 0..1000 {
            if !stage.titles().is_empty() {
                break;
            }
            stage.settle();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(stage.titles(), ["Server List Could Not Be Loaded"]);
        assert_eq!(JoinMode::NearestServer.label(&stage.app.core), "Join Lowest Ping");
        let _search = stage.app.core.launcher.search().unwrap();
        assert_eq!(JoinMode::NearestServer.label(&stage.app.core), "Measuring...");
    }

    #[test]
    fn the_join_button_does_the_same_in_both_interfaces() {
        for interface in Interface::ALL {
            for (saved, title) in [
                ("place", "Missing Place ID"),
                ("user", "Missing Username"),
                ("job_id", "Missing Info"),
                ("small_server", "Missing Info"),
                ("nearest_server", "Missing Info"),
                ("unknown", "Missing Place ID"),
            ] {
                let folder = tempfile::tempdir().unwrap();
                let mut stage = stage(folder.path());
                stage.app.set_interface(interface);
                stage.app.core.save_setting(JoinMode::SETTING, saved);
                stage.settle();
                let (width, height) = stage.windows[&WindowKey::Main].image().dimensions();
                let button = match interface {
                    Interface::Classic => pos2(width as f32 - 120.0, 249.0),
                    Interface::Modern => pos2(width as f32 - 80.0, height as f32 - 42.0),
                };
                stage.click(button);
                assert_eq!(stage.titles(), [title], "{interface:?} {saved}");
            }
        }
    }

    #[test]
    fn a_user_is_picked_from_the_recent_ones() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = stage(folder.path());
        stage.app.core.save_setting(JoinMode::SETTING, "user");
        for name in ["First", "Second"] {
            stage.app.core.recent_users.add(name).unwrap();
        }
        stage.settle();
        // The arrow at the end of the box, then the lower one of two users above a line and the menu that removes.
        stage.click((836.0, 578.0));
        assert!(stage.app.core.menu_is_open());
        stage.click((700.0, 560.0 - 3.0 - 23.0 - 5.0 - 12.0));
        assert_eq!(stage.app.pages.accounts.user, "First");
        assert!(stage.titles().is_empty(), "picking does not join yet");
    }

    /// The place of an account in both interfaces.
    fn place(interface: Interface, index: usize) -> Pos2 {
        match interface {
            Interface::Classic => pos2(300.0, 164.0 + 28.0 * index as f32),
            Interface::Modern => FIRST + vec2(NEXT * index as f32, 0.0),
        }
    }

    #[test]
    fn boxes_add_accounts_only_when_they_are_shown() {
        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = stage(folder.path());
            stage.app.set_interface(interface);
            // It was a setting before, which does not matter any more.
            stage.app.core.save_setting("enable_multi_select", false);
            stage.settle();
            stage.click(place(interface, 2));
            assert_eq!(selected(&mut stage), ["C"], "{interface:?}");
            stage.app.pages.accounts.ticking = true;
            stage.click(place(interface, 0));
            assert_eq!(selected(&mut stage), ["A", "C"]);
            stage.click(place(interface, 2));
            assert_eq!(selected(&mut stage), ["A"]);
        }
    }

    #[test]
    fn a_frame_selects_like_in_a_file_manager() {
        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = stage(folder.path());
            stage.app.set_interface(interface);
            stage.settle();
            // From the empty room below the accounts.
            let below = place(interface, 2) + vec2(0.0, 150.0);
            drag(&mut stage, below, place(interface, 1));
            assert_eq!(selected(&mut stage), ["B", "C"], "{interface:?}");
            // From an account that is not selected.
            drag(&mut stage, place(interface, 0), place(interface, 1));
            assert_eq!(selected(&mut stage), ["A", "B"]);
            stage.click(below - vec2(0.0, 40.0));
            assert!(selected(&mut stage).is_empty());
        }
    }

    #[test]
    fn several_accounts_are_sent_together() {
        for interface in Interface::ALL {
            let folder = tempfile::tempdir().unwrap();
            let mut stage = stage(folder.path());
            stage.app.set_interface(interface);
            stage.app.core.save_setting("multi_roblox_enabled", true);
            stage.settle();
            // An account that is selected already would be moved.
            stage.click(place(interface, 2));
            drag(&mut stage, place(interface, 0), place(interface, 1));
            let (width, height) = stage.windows[&WindowKey::Main].image().dimensions();
            let button = match interface {
                Interface::Classic => pos2(290.0, height as f32 - 78.0),
                Interface::Modern => pos2(width as f32 / 2.0 + 20.0, height as f32 - 121.0),
            };
            stage.click(button);
            assert_eq!(stage.titles(), ["Same Server"], "{interface:?}");
            assert_eq!(selected(&mut stage), ["A", "B"], "the bar does not change the selection");
        }
    }
}
