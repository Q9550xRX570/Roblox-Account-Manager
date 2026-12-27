//! Search for games and the favorite games.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::{Align2, Key, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use image::RgbaImage;

use super::{ButtonRow, Dialog, dialog_button, paint_lines, tab_bar, wrap};
use crate::accounts::encryption::random_bytes;
use crate::core::{Outcome, StopGuard};
use crate::features::game_search::{self, Page};
use crate::features::games::Game;
use crate::roblox::is_place_id;
use crate::say;
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pictures;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{
    Field, Look, Menu, Scroll, area, button, check_box, clipped, list_frame, pointer_over, tip,
};

const LABEL: Font = Font::regular(11.0);
const CELL: Vec2 = vec2(146.0, 190.0);
const LINE: f32 = 96.0;
const SEARCH_TIMER: &str = "game search";

/// What happened to the search or the favorites meanwhile.
enum News {
    Pages(Outcome<Vec<Page>>),
    Favorites(Vec<Game>),
    Picture(String, Arc<RgbaImage>),
}

pub struct GamesSelector {
    session: String,
    favorites_tab: bool,
    list_view: bool,
    search: String,
    /// The search that is shown.
    query: String,
    pages: Vec<Page>,
    page: usize,
    /// The page that is loading.
    wanted: Option<usize>,
    status: String,
    selected: Option<Game>,
    favorites: Vec<Game>,
    selected_favorite: Option<Game>,
    pictures: HashMap<String, Arc<RgbaImage>>,
    /// Results of older searches are ignored.
    turn: u64,
    work: StopGuard,
    favorites_turn: u64,
    favorites_work: StopGuard,
    opened: bool,
}

fn new_session() -> String {
    let mut bytes: [u8; 16] = random_bytes();
    bytes[6] = bytes[6] & 0x0F | 0x40;
    bytes[8] = bytes[8] & 0x3F | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Hands news to the open window.
fn tell(app: &mut App, turn: u64, news: News) {
    let Some(dialog) = app.core.dialogs.take_out::<GamesSelector>() else {
        return;
    };
    let (id, mut selector) = dialog;
    selector.receive(&mut app.core, turn, news);
    app.core.dialogs.put_in(id, selector);
}

impl GamesSelector {
    pub fn new(core: &mut Core) -> Self {
        let mut selector = Self {
            session: new_session(),
            favorites_tab: false,
            list_view: false,
            search: String::new(),
            query: String::new(),
            pages: Vec::new(),
            page: 0,
            wanted: None,
            status: String::new(),
            selected: None,
            favorites: core.favorites.list(),
            selected_favorite: None,
            pictures: HashMap::new(),
            turn: 0,
            work: StopGuard::default(),
            favorites_turn: 1 << 32,
            favorites_work: StopGuard::default(),
            opened: false,
        };
        selector.start_search(core);
        selector.load_favorites(core);
        selector
    }

    fn start_search(&mut self, core: &mut Core) {
        core.stop_timer(SEARCH_TIMER);
        self.query = self.search.trim().to_owned();
        self.pages.clear();
        self.page = 0;
        self.selected = None;
        self.request_page(core, 0, String::new());
    }

    fn request_page(&mut self, core: &Core, page: usize, token: String) {
        self.turn += 1;
        self.work = StopGuard::default();
        self.wanted = Some(page);
        self.status = if self.query.is_empty() {
            "Loading popular games...".into()
        } else {
            format!("Loading page {}...", page + 1)
        };
        let (turn, query, session) = (self.turn, self.query.clone(), self.session.clone());
        core.tasks.run(
            "game search",
            move || game_search::search(&query, &session, &token),
            move |app, result| tell(app, turn, News::Pages(result)),
        );
    }

    fn load_pictures(&self, core: &Core, games: &[Game]) {
        let missing: Vec<Game> = games
            .iter()
            .filter(|game| !self.pictures.contains_key(&game.universe_id))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let (turn, stop) = if self.favorites_tab_games(games) {
            (self.favorites_turn, self.favorites_work.0.clone())
        } else {
            (self.turn, self.work.0.clone())
        };
        let tasks = core.tasks.clone();
        let load = move || {
            game_search::load_pictures(&missing, &stop, &|universe, bytes| {
                if let Some(picture) = pictures::decode(&bytes) {
                    tasks.post(move |app| {
                        tell(app, turn, News::Picture(universe, Arc::new(picture)))
                    });
                }
            });
        };
        core.tasks.run("game pictures", load, |_, ()| {});
    }

    fn favorites_tab_games(&self, games: &[Game]) -> bool {
        std::ptr::eq(games.as_ptr(), self.favorites.as_ptr())
    }

    fn load_favorites(&mut self, core: &Core) {
        self.favorites = core.favorites.list();
        self.favorites_turn += 1;
        self.favorites_work = StopGuard::default();
        if self.favorites.is_empty() {
            return;
        }
        let (turn, favorites) = (self.favorites_turn, self.favorites.clone());
        core.tasks.run(
            "favorite games",
            move || game_search::complete(&favorites),
            move |app, games| tell(app, turn, News::Favorites(games)),
        );
    }

    fn receive(&mut self, core: &mut Core, turn: u64, news: News) {
        if turn != self.turn && turn != self.favorites_turn {
            return;
        }
        match news {
            News::Pages(Ok(pages)) => {
                self.page = self.wanted.take().unwrap_or(0);
                self.pages.extend(pages);
                self.selected = None;
                self.show_count();
                if let Some(page) = self.pages.get(self.page) {
                    self.load_pictures(core, &page.games);
                }
            }
            News::Pages(Err(failure)) => {
                self.wanted = None;
                self.status = failure.message;
            }
            News::Favorites(games) => {
                for game in games.iter().filter(|game| !game.universe_id.is_empty()) {
                    if let Err(error) = core.favorites.update(game) {
                        say!("[WARNING] Favorite games could not be saved: {error}");
                    }
                }
                if let Some(selected) = &mut self.selected_favorite
                    && let Some(game) = games.iter().find(|game| same(game, selected))
                {
                    selected.clone_from(game);
                }
                self.favorites = games;
                self.load_pictures(core, &self.favorites);
            }
            News::Picture(universe, picture) => {
                self.pictures.insert(universe, picture);
            }
        }
    }

    fn show_count(&mut self) {
        let count = self.pages.get(self.page).map_or(0, |page| page.games.len());
        self.status = if count == 0 {
            "No games found. Try a different search.".into()
        } else {
            let kind = if self.query.is_empty() {
                "popular games"
            } else {
                "games found"
            };
            format!("{count} {kind}. Select a game to apply its Place ID.")
        };
    }

    fn open_page(&mut self, core: &Core, page: usize) {
        self.selected = None;
        if page < self.pages.len() {
            self.turn += 1;
            self.work = StopGuard::default();
            self.page = page;
            self.show_count();
            self.load_pictures(core, &self.pages[page].games);
        } else if let Some(last) = self.pages.last().filter(|last| !last.next.is_empty()) {
            self.request_page(core, page, last.next.clone());
        }
    }

    fn browse(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let s = style();
        let left = rect.min.x;
        let line = |y: f32| area(left, y, rect.width(), 15.0);
        text::label(
            ui.painter(),
            line(55.0),
            Align2::LEFT_CENTER,
            "Search games",
            LABEL,
            s.text,
        );
        let search = dialog_button("Search").enabled(self.wanted.is_none());
        let width = search.width(ui.painter());
        let before = self.search.clone();
        let field = Field::new("search", &mut self.search)
            .placeholder("Search Roblox games...")
            .limit(100)
            .clear_button()
            .focus(!self.opened)
            .show(ui, area(left, 80.0, rect.width() - width - 10.0, 34.0));
        let pressed = search
            .show(ui, area(rect.max.x - width, 81.0, width, 32.0))
            .clicked();
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if self.search != before {
            self.turn += 1;
            self.work = StopGuard::default();
            self.wanted = None;
            self.pages.clear();
            self.page = 0;
            self.selected = None;
            let searching = !self.search.trim().is_empty();
            self.status = if searching {
                "Searching..."
            } else {
                "Loading popular games..."
            }
            .into();
            core.restart_timer(SEARCH_TIMER, Duration::from_millis(350), |app| {
                if let Some((id, mut selector)) = app.core.dialogs.take_out::<Self>() {
                    selector.start_search(&mut app.core);
                    app.core.dialogs.put_in(id, selector);
                }
            });
        }
        if pressed || entered {
            field.request_focus();
            self.start_search(core);
        }
        text::label(
            ui.painter(),
            line(124.0),
            Align2::LEFT_CENTER,
            &self.status,
            LABEL,
            s.muted,
        );

        let bottom = rect.max.y - 32.0;
        let list = Rect::from_min_max(pos2(left, 149.0), pos2(rect.max.x, bottom - 10.0));
        let games = self
            .pages
            .get(self.page)
            .map(|page| page.games.clone())
            .unwrap_or_default();
        let mut selected = self.selected.clone();
        let applied = self.game_list(core, ui, list, &games, &mut selected, false);
        if self.wanted.is_none() {
            self.selected = selected;
        }

        let idle = self.wanted.is_none();
        let more = self.pages.last().is_some_and(|last| !last.next.is_empty());
        let count = self.pages.len() + usize::from(more);
        let previous = dialog_button("Previous").enabled(idle && self.page > 0);
        let next = dialog_button("Next").enabled(idle && self.page + 1 < count);
        let width = previous.width(ui.painter());
        if previous.show(ui, area(left, bottom, width, 32.0)).clicked() {
            self.open_page(core, self.page - 1);
        }
        let label = format!("Page {}", self.page + 1);
        let place = area(left + width + 10.0, bottom, 100.0, 32.0);
        let label = text::label(
            ui.painter(),
            place,
            Align2::LEFT_CENTER,
            &label,
            LABEL,
            s.muted,
        );
        let width = next.width(ui.painter());
        let at = area(
            place.min.x + label.width().ceil() + 10.0,
            bottom,
            width,
            32.0,
        );
        if next.show(ui, at).clicked() {
            self.open_page(core, self.page + 1);
        }
        applied && idle
    }

    fn favorites(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let s = style();
        let status = match self.favorites.len() {
            0 => "No favorites yet. Use Add Favorite Game, or right-click a game in Browse."
                .to_owned(),
            1 => "1 favorite game.".to_owned(),
            count => format!("{count} favorite games."),
        };
        let line = area(rect.min.x, 55.0, rect.width() - 165.0, 39.0);
        text::label(
            ui.painter(),
            line,
            Align2::LEFT_CENTER,
            &status,
            LABEL,
            s.muted,
        );
        let add = button("Add Favorite Game")
            .icon(Icon::Plus)
            .font(Font::regular(12.0))
            .no_focus_ring();
        if add
            .show(ui, area(rect.max.x - 155.0, 55.0, 155.0, 39.0))
            .clicked()
        {
            core.open(AddFavorite::default());
        }
        let list = Rect::from_min_max(pos2(rect.min.x, 104.0), rect.max);
        let games = self.favorites.clone();
        let mut selected = self.selected_favorite.take();
        let applied = self.game_list(core, ui, list, &games, &mut selected, true);
        self.selected_favorite = selected;
        applied
    }

    /// Returns whether a game was double-clicked.
    fn game_list(
        &mut self,
        core: &mut Core,
        ui: &mut Ui,
        rect: Rect,
        games: &[Game],
        selected: &mut Option<Game>,
        favorites: bool,
    ) -> bool {
        let inner = list_frame(ui, rect);
        let s = style();
        let list_view = self.list_view;
        // The wide layout changes when the scroll bar takes some of the room.
        let columns = |width: f32| {
            if list_view {
                1
            } else {
                ((width / CELL.x) as usize).max(1)
            }
        };
        let row = if list_view { LINE } else { CELL.y };
        let length = |width: f32| games.len().div_ceil(columns(width)) as f32 * row;
        let salt = if favorites { "favorites" } else { "games" };
        let mut scroll = Scroll::vertical(ui, salt, inner, length(inner.width()));
        if scroll.view.width() < inner.width() {
            scroll = Scroll::vertical(ui, salt, inner, length(scroll.view.width()));
        }
        let (view, origin) = (scroll.view, scroll.origin());
        let columns = columns(view.width());
        let mut applied = false;
        clipped(ui, salt, view, |ui| {
            for (index, game) in games.iter().enumerate() {
                let line = (index / columns) as f32;
                let cell = if list_view {
                    area(
                        origin.x + 4.0,
                        origin.y + line * LINE + 4.0,
                        view.width() - 8.0,
                        88.0,
                    )
                } else {
                    let x = origin.x + (index % columns) as f32 * CELL.x;
                    Rect::from_min_size(pos2(x, origin.y + line * CELL.y), CELL)
                };
                if !cell.intersects(view) {
                    continue;
                }
                let response = ui.interact(cell, ui.scope_id().with(index), Sense::click());
                if response.is_pointer_button_down_on() || response.secondary_clicked() {
                    *selected = Some(game.clone());
                }
                let is_selected = selected
                    .as_ref()
                    .is_some_and(|selected| same(selected, game));
                if is_selected {
                    let border = Stroke::new(1.0, s.accent);
                    ui.painter()
                        .rect(cell, 0.0, s.select, border, StrokeKind::Inside);
                } else if pointer_over(ui, cell) {
                    ui.painter().rect_filled(cell, 0.0, s.hover);
                }
                self.paint_game(ui, cell, game);
                let private = if game.private_server.is_empty() {
                    ""
                } else {
                    "\nPrivate server"
                };
                tip(
                    ui,
                    &response,
                    &format!("{}\nPlace ID: {}{private}", game.name, game.place_id),
                );
                applied |= response.double_clicked();
                if response.secondary_clicked()
                    && let Some(at) = response.interact_pointer_pos()
                {
                    core.open_menu(at, game_menu(game, favorites));
                }
            }
        });
        scroll.finish(ui);
        applied
    }

    fn paint_game(&self, ui: &Ui, cell: Rect, game: &Game) {
        let s = style();
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(cell));
        let side = if self.list_view { 72.0 } else { 128.0 };
        let image = area(cell.min.x + 8.0, cell.min.y + 8.0, side, side);
        let load = || {
            self.pictures
                .get(&game.universe_id)
                .map(|picture| (**picture).clone())
        };
        // A picture that arrives later needs another name than the missing one.
        let known = self.pictures.contains_key(&game.universe_id);
        let square = pictures::Shape::Square;
        if !known || !pictures::paint(&painter, image, ("game", &game.universe_id), square, load) {
            painter.rect_filled(image, 0.0, s.input);
            Icon::Home.paint(&painter, image.center() - Vec2::splat(12.0), 24.0, s.muted);
        }
        if !game.private_server.is_empty() {
            let font = Font::bold(9.0);
            let width = text::width(&painter, "PRIVATE", font).ceil() + 10.0;
            let badge = area(image.min.x + 4.0, image.min.y + 4.0, width, 16.0);
            painter.rect_filled(badge, 0.0, s.accent);
            text::label(
                &painter,
                badge,
                Align2::CENTER_CENTER,
                "PRIVATE",
                font,
                s.on_accent,
            );
        }
        let title = Font::bold(12.0);
        let (x, y) = if self.list_view {
            (cell.min.x + 92.0, cell.min.y + 12.0)
        } else {
            (cell.min.x + 8.0, cell.min.y + 142.0)
        };
        let room = cell.max.x - 8.0 - x;
        let most = 2;
        let mut lines = wrap(ui.ctx(), &game.name, title, room);
        lines.truncate(most);
        paint_lines(ui, x, y, &lines, title, s.text);
        if self.list_view {
            let private = if game.private_server.is_empty() {
                ""
            } else {
                "   Private server"
            };
            let details = format!("Place ID: {}{private}", game.place_id);
            paint_lines(
                ui,
                x,
                cell.min.y + 58.0,
                &[details],
                Font::regular(10.0),
                s.muted,
            );
        }
    }

    /// Saves a favorite and shows it.
    fn add_favorite(core: &mut Core, game: Game) {
        match core.favorites.add(game) {
            Ok(_) => {}
            Err(error) => {
                let title = "Favorite Games";
                return core.show_error(
                    title,
                    format!("The favorite game could not be saved:\n{error}"),
                );
            }
        }
        if let Some((id, mut selector)) = core.dialogs.take_out::<Self>() {
            selector.load_favorites(core);
            core.dialogs.put_in(id, selector);
        }
    }
}

fn same(a: &Game, b: &Game) -> bool {
    a.place_id == b.place_id && a.private_server == b.private_server
}

fn game_menu(game: &Game, favorite: bool) -> Menu<Action> {
    let mut menu: Menu<Action> = Menu::default();
    let place_id = game.place_id.clone();
    menu.add(
        "Copy PlaceID",
        Box::new(move |app: &mut App| app.core.copy(place_id)),
    );
    let game = game.clone();
    if favorite {
        let remove: Action = Box::new(move |app| {
            if let Err(error) = app
                .core
                .favorites
                .remove(&game.place_id, &game.private_server)
            {
                let text = format!("The favorite game could not be removed:\n{error}");
                app.core.show_error("Favorite Games", text);
            }
            if let Some((id, mut selector)) = app.core.dialogs.take_out::<GamesSelector>() {
                selector.selected_favorite = None;
                selector.load_favorites(&app.core);
                app.core.dialogs.put_in(id, selector);
            }
        });
        menu.add("Remove from Favorites", remove);
    } else {
        let add: Action = Box::new(move |app| {
            say!(
                "[SUCCESS] Added favorite: {} (Place {})",
                game.name,
                game.place_id
            );
            GamesSelector::add_favorite(&mut app.core, game);
        });
        menu.add("Add to Favorites", add);
    }
    menu
}

impl Dialog for GamesSelector {
    fn title(&self) -> String {
        "Games Selector".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        vec2(660.0, 580.0)
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(440.0, 380.0))
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let window = ui.max_rect();
        let tab = usize::from(self.favorites_tab);
        if let Some(tab) = tab_bar(ui, 16.0, 16.0, &["Browse", "Favorites"], tab) {
            self.favorites_tab = tab == 1;
        }
        let bottom = window.max.y - 48.0;
        let page = Rect::from_min_max(pos2(16.0, 45.0), pos2(window.max.x - 16.0, bottom - 10.0));
        let mut apply = if self.favorites_tab {
            self.favorites(core, ui, page)
        } else {
            self.browse(core, ui, page)
        };
        self.opened = true;

        check_box(
            ui,
            area(16.0, bottom + 8.0, 66.0, 15.0),
            "List View",
            &mut self.list_view,
            true,
            "",
        );
        let selected = if self.favorites_tab {
            &self.selected_favorite
        } else {
            &self.selected
        };
        let ready = selected.is_some() && (self.favorites_tab || self.wanted.is_none());
        let button = dialog_button("Apply to Field")
            .font(Font::semibold(11.0))
            .look(Look::Primary)
            .enabled(ready);
        let width = button.width(ui.painter());
        let right = window.max.x - 16.0;
        apply |= button
            .show(ui, area(right - width, bottom, width, 32.0))
            .clicked();
        let close =
            ButtonRow::wide(&["Close"])
                .default(None)
                .show(ui, right - width - 10.0, bottom);
        if apply && let Some(game) = selected.clone() {
            core.act(move |app| {
                app.pages
                    .accounts
                    .set_game(&game.place_id, &game.private_server)
            });
            return false;
        }
        close.is_none()
    }
}

#[derive(Default)]
struct AddFavorite {
    place_id: String,
    private_server: String,
    wrong: bool,
    opened: bool,
}

impl Dialog for AddFavorite {
    fn title(&self) -> String {
        "Add Favorite Game".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        vec2(380.0, if self.wrong { 217.0 } else { 194.0 })
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let s = style();
        let label = |ui: &Ui, y: f32, label: &str, color| {
            text::label(
                ui.painter(),
                area(16.0, y, 348.0, 15.0),
                Align2::LEFT_CENTER,
                label,
                LABEL,
                color,
            );
        };
        label(ui, 16.0, "Place ID", s.text);
        Field::new("place", &mut self.place_id)
            .placeholder("e.g. 920587237")
            .limit(20)
            .focus(!self.opened)
            .show(ui, area(16.0, 39.0, 348.0, 34.0));
        label(ui, 81.0, "Private Server Link (Optional)", s.text);
        Field::new("server", &mut self.private_server)
            .placeholder("VIP Link or Link Code")
            .show(ui, area(16.0, 104.0, 348.0, 34.0));
        self.opened = true;
        let mut row = ButtonRow::wide(&["Add Favorite", "Cancel"]);
        row.gap = 8.0;
        let mut top = 146.0;
        if self.wrong {
            label(ui, 146.0, "Enter a numeric Place ID.", s.warning);
            top += 23.0;
        }
        match row.show(ui, 364.0, top) {
            Some(0) => {
                let game = Game {
                    place_id: self.place_id.trim().to_owned(),
                    private_server: self.private_server.trim().to_owned(),
                    ..Game::default()
                };
                if !is_place_id(&game.place_id) {
                    self.wrong = true;
                    return true;
                }
                core.act(move |app| {
                    say!("[SUCCESS] Added favorite Place {}", game.place_id);
                    let selected = game.clone();
                    GamesSelector::add_favorite(&mut app.core, game);
                    if let Some(selector) = app.core.dialogs.find::<GamesSelector>() {
                        selector.favorites_tab = true;
                        selector.selected_favorite = Some(selected);
                    }
                });
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}
