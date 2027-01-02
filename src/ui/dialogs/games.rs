//! Search for games and the favorite games.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::{Align2, Key, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use image::RgbaImage;

use super::{ButtonRow, Dialog, dialog_button, modern, paint_lines, tab_bar, wrap};
use crate::core::language::shown;
use crate::accounts::encryption::random_bytes;
use crate::core::{Outcome, StopGuard};
use crate::features::game_search::{self, Page};
use crate::features::games::Game;
use crate::roblox::is_place_id;
use crate::say;
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::form;
use crate::ui::pages::modern::{FromRight, NAME, card, empty, with_scroll_bar};
use crate::ui::pictures;
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{
    Field, Look, Menu, Scroll, area, button, check_box, clipped, list_frame, pointer_over, switch, tip,
};

const LABEL: Font = Font::regular(11.0);
const CELL: Vec2 = vec2(146.0, 190.0);
const LINE: f32 = 96.0;
/// The narrowest card of the modern interface, and the room between two of them.
const CARD: f32 = 140.0;
const GAP: f32 = 10.0;
const SEARCH_TIMER: &str = "game search";
/// Longer names of the user would make menus too wide.
pub const LONGEST_NAME: usize = 40;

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
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Where the games are in the list.
struct Grid {
    columns: usize,
    /// From one game to the next one.
    step: Vec2,
    /// The game itself, seen from its corner.
    cell: Rect,
}

impl Grid {
    fn new(width: f32, list_view: bool) -> Self {
        let fitting = |cell: f32, gap: f32| (((width + gap) / (cell + gap)) as usize).max(1);
        match (style().modern, list_view) {
            (false, true) => Self { columns: 1, step: vec2(width, LINE), cell: area(4.0, 4.0, width - 8.0, 88.0) },
            (false, false) => {
                Self { columns: fitting(CELL.x, 0.0), step: CELL, cell: Rect::from_min_size(pos2(0.0, 0.0), CELL) }
            }
            (true, true) => Self { columns: 1, step: vec2(width, 72.0), cell: area(0.0, 0.0, width, 64.0) },
            (true, false) => {
                let columns = fitting(CARD, GAP);
                let step = (width + GAP) / columns as f32;
                let cell = vec2((step - GAP).floor(), (step - GAP).floor() + 38.0);
                Self { columns, step: vec2(step, cell.y + GAP), cell: Rect::from_min_size(pos2(0.0, 0.0), cell) }
            }
        }
    }

    /// Height of all games together.
    fn length(&self, count: usize) -> f32 {
        let gap = if style().modern { self.step.y - self.cell.height() } else { 0.0 };
        (count.div_ceil(self.columns) as f32 * self.step.y - gap).max(0.0)
    }

    fn place(&self, index: usize) -> Rect {
        let step = vec2((index % self.columns) as f32 * self.step.x, (index / self.columns) as f32 * self.step.y);
        self.cell.translate(step.round())
    }
}

/// Hands news to the open window.
fn tell(app: &mut App, turn: u64, news: News) {
    let Some(dialog) = app.core.dialogs.take_out::<GamesSelector>() else { return };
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
            turn: super::first_turn(),
            work: StopGuard::default(),
            favorites_turn: super::first_turn(),
            favorites_work: StopGuard::default(),
            opened: false,
        };
        selector.start_search(core);
        selector.load_favorites(core);
        selector
    }

    /// Begins with the favorites.
    pub fn with_favorites(mut self) -> Self {
        self.favorites_tab = true;
        self
    }

    /// Shows the favorites as they are saved now, when the window is open. Returns whether it is.
    pub fn reload(core: &mut Core) -> bool {
        let Some((id, mut selector)) = core.dialogs.take_out::<Self>() else { return false };
        selector.load_favorites(core);
        if let Some(selected) = &selector.selected_favorite
            && !selector.favorites.iter().any(|game| same(game, selected))
        {
            selector.selected_favorite = None;
        }
        core.dialogs.put_in(id, selector);
        true
    }

    /// Shows a favorite, when the window is open.
    pub fn select_favorite(core: &mut Core, game: Game) {
        if let Some(selector) = core.dialogs.find::<Self>() {
            selector.favorites_tab = true;
            selector.selected_favorite = Some(game);
        }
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
        let missing: Vec<Game> =
            games.iter().filter(|game| !self.pictures.contains_key(&game.universe_id)).cloned().collect();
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
                    tasks.post(move |app| tell(app, turn, News::Picture(universe, Arc::new(picture))));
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
            let kind = if self.query.is_empty() { "popular games" } else { "games found" };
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
        text::label(ui.painter(), line(55.0), Align2::LEFT_CENTER, "Search games", LABEL, s.text);
        let search = dialog_button("Search").enabled(self.wanted.is_none());
        let width = search.width(ui.painter());
        let field = self.search_field(core, ui, area(left, 80.0, rect.width() - width - 10.0, 34.0));
        if search.show(ui, area(rect.max.x - width, 81.0, width, 32.0)).clicked() {
            field.request_focus();
            self.start_search(core);
        }
        text::label(ui.painter(), line(124.0), Align2::LEFT_CENTER, &self.status, LABEL, s.muted);

        let bottom = rect.max.y - 32.0;
        let list = Rect::from_min_max(pos2(left, 149.0), pos2(rect.max.x, bottom - 10.0));
        let applied = self.found_games(core, ui, list);
        self.page_buttons(core, ui, pos2(left, bottom), 32.0);
        applied
    }

    /// Searches on its own a moment after the user has written something.
    fn search_field(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> Response {
        let before = self.search.clone();
        let field = Field::new("search", &mut self.search)
            .placeholder("Search Roblox games...")
            .limit(100)
            .clear_button()
            .focus(!self.opened);
        let field = if style().modern { field.font(form::font()).pill(Icon::Search) } else { field };
        let field = field.show(ui, rect);
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if self.search != before {
            self.turn += 1;
            self.work = StopGuard::default();
            self.wanted = None;
            self.pages.clear();
            self.page = 0;
            self.selected = None;
            let searching = !self.search.trim().is_empty();
            self.status = if searching { "Searching..." } else { "Loading popular games..." }.into();
            core.restart_timer(SEARCH_TIMER, Duration::from_millis(350), |app| {
                if let Some((id, mut selector)) = app.core.dialogs.take_out::<Self>() {
                    selector.start_search(&mut app.core);
                    app.core.dialogs.put_in(id, selector);
                }
            });
        }
        if entered {
            field.request_focus();
            self.start_search(core);
        }
        field
    }

    /// The page of the search that is open. Returns whether a game was double-clicked.
    fn found_games(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let games = self.pages.get(self.page).map(|page| page.games.clone()).unwrap_or_default();
        let mut selected = self.selected.clone();
        let applied = self.game_list(core, ui, rect, &games, &mut selected, false);
        if self.wanted.is_none() {
            self.selected = selected;
        }
        applied && self.wanted.is_none()
    }

    fn page_buttons(&mut self, core: &Core, ui: &mut Ui, corner: Pos2, height: f32) {
        let s = style();
        let button = |name| {
            let button = dialog_button(name);
            if s.modern { button.look(Look::Clear) } else { button }
        };
        let idle = self.wanted.is_none();
        let more = self.pages.last().is_some_and(|last| !last.next.is_empty());
        let count = self.pages.len() + usize::from(more);
        let previous = button("Previous").enabled(idle && self.page > 0);
        let next = button("Next").enabled(idle && self.page + 1 < count);
        let width = previous.width(ui.painter());
        if previous.show(ui, area(corner.x, corner.y, width, height)).clicked() {
            self.open_page(core, self.page - 1);
        }
        let label = format!("Page {}", self.page + 1);
        let place = area(corner.x + width + 10.0, corner.y, 100.0, height);
        let label = text::label(ui.painter(), place, Align2::LEFT_CENTER, &label, LABEL, s.muted);
        let width = next.width(ui.painter());
        let at = area(place.min.x + label.width().ceil() + 10.0, corner.y, width, height);
        if next.show(ui, at).clicked() {
            self.open_page(core, self.page + 1);
        }
    }

    fn favorites(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let s = style();
        let status = self.count_of_favorites();
        let line = area(rect.min.x, 55.0, rect.width() - 165.0, 39.0);
        text::label(ui.painter(), line, Align2::LEFT_CENTER, &status, LABEL, s.muted);
        let add = button("Add Favorite Game").icon(Icon::Plus).font(Font::regular(12.0)).no_focus_ring();
        if add.show(ui, area(rect.max.x - 155.0, 55.0, 155.0, 39.0)).clicked() {
            core.open(AddFavorite::default());
        }
        self.favorite_games(core, ui, Rect::from_min_max(pos2(rect.min.x, 104.0), rect.max))
    }

    fn count_of_favorites(&self) -> String {
        match self.favorites.len() {
            0 => "No favorites yet. Use Add Favorite Game, or right-click a game in Browse.".to_owned(),
            1 => "1 favorite game.".to_owned(),
            count => format!("{count} favorite games."),
        }
    }

    /// Returns whether a game was double-clicked.
    fn favorite_games(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let games = self.favorites.clone();
        let mut selected = self.selected_favorite.take();
        let applied = self.game_list(core, ui, rect, &games, &mut selected, true);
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
        let s = style();
        let inner = if s.modern { with_scroll_bar(rect) } else { list_frame(ui, rect) };
        let list_view = self.list_view;
        let salt = if favorites { "favorites" } else { "games" };
        let grid = Grid::new(if s.modern { rect.width() } else { inner.width() }, list_view);
        let mut scroll = Scroll::vertical(ui, salt, inner, grid.length(games.len()));
        // The classic layout changes when the scroll bar takes some of the room.
        let grid = if s.modern { grid } else { Grid::new(scroll.view.width(), list_view) };
        if !s.modern && scroll.view.width() < inner.width() {
            scroll = Scroll::vertical(ui, salt, inner, grid.length(games.len()));
        }
        let (view, origin) = (scroll.view, scroll.origin());
        let mut applied = false;
        clipped(ui, salt, view, |ui| {
            for (index, game) in games.iter().enumerate() {
                let cell = grid.place(index).translate(origin.to_vec2());
                if !cell.intersects(view) {
                    continue;
                }
                let response = ui.interact(cell, ui.scope_id().with(index), Sense::click());
                if response.is_pointer_button_down_on() || response.secondary_clicked() {
                    *selected = Some(game.clone());
                }
                let is_selected = selected.as_ref().is_some_and(|selected| same(selected, game));
                if s.modern {
                    ui.painter().add(card(cell, is_selected, pointer_over(ui, cell)));
                } else if is_selected {
                    let border = Stroke::new(1.0, s.accent);
                    ui.painter().rect(cell, 0.0, s.select, border, StrokeKind::Inside);
                } else if pointer_over(ui, cell) {
                    ui.painter().rect_filled(cell, 0.0, s.hover);
                }
                self.paint_game(ui, cell, game);
                let private = if game.private_server.is_empty() { "" } else { "\nPrivate server" };
                let original =
                    if game.custom_name.is_empty() { String::new() } else { format!("\nOn Roblox: {}", game.name) };
                tip(ui, &response, &format!("{}{original}\nPlace ID: {}{private}", game.title(), game.place_id));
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
        let side = match (s.modern, self.list_view) {
            (false, true) => 72.0,
            (false, false) => 128.0,
            (true, true) => cell.height() - 16.0,
            (true, false) => cell.width() - 16.0,
        };
        let image = area(cell.min.x + 8.0, cell.min.y + 8.0, side, side);
        let load = || self.pictures.get(&game.universe_id).map(|picture| (**picture).clone());
        // A picture that arrives later needs another name than the missing one.
        let known = self.pictures.contains_key(&game.universe_id);
        let shape = if s.modern { pictures::Shape::Rounded(8) } else { pictures::Shape::Square };
        if !known || !pictures::paint(&painter, image, ("game", &game.universe_id), shape, load) {
            let (radius, fill) = if s.modern { (8.0, s.select) } else { (0.0, s.input) };
            painter.rect_filled(image, radius, fill);
            Icon::Home.paint(&painter, image.center() - Vec2::splat(12.0), 24.0, s.muted);
        }
        if !game.private_server.is_empty() {
            let font = Font::bold(9.0);
            let width = text::width(&painter, "PRIVATE", font).ceil() + 10.0;
            let badge = area(image.min.x + 4.0, image.min.y + 4.0, width, 16.0);
            painter.rect_filled(badge, if s.modern { 8.0 } else { 0.0 }, s.accent);
            text::label(&painter, badge, Align2::CENTER_CENTER, "PRIVATE", font, s.on_accent);
        }
        if s.modern {
            return self.paint_modern_name(ui, &painter, cell, image, game);
        }
        let title = Font::bold(12.0);
        let (x, y) = if self.list_view {
            (cell.min.x + 92.0, cell.min.y + 12.0)
        } else {
            (cell.min.x + 8.0, cell.min.y + 142.0)
        };
        let room = cell.max.x - 8.0 - x;
        let most = 2;
        let mut lines = text::verbatim(|| wrap(ui.ctx(), game.title(), title, room));
        lines.truncate(most);
        paint_lines(ui, x, y, &lines, title, s.text);
        if self.list_view {
            let private = if game.private_server.is_empty() { "" } else { "   Private server" };
            let details = format!("Place ID: {}{private}", game.place_id);
            paint_lines(ui, x, cell.min.y + 58.0, &[shown(&details).into_owned()], Font::regular(10.0), s.muted);
        }
    }

    fn paint_modern_name(&self, ui: &Ui, painter: &Painter, cell: Rect, image: Rect, game: &Game) {
        let s = style();
        if self.list_view {
            let private = if game.private_server.is_empty() { "" } else { "   Private server" };
            let details = format!("Place ID: {}{private}", game.place_id);
            let x = image.max.x + 12.0;
            let details = shown(&details);
            for (words, font, color, y) in [(game.title(), NAME, s.text, -17.0), (&details, LABEL, s.muted, 2.0)] {
                let place = area(x, cell.center().y + y, cell.max.x - 12.0 - x, 16.0);
                text::verbatim(|| text::elided(painter, place, Align2::LEFT_CENTER, words, font, color, Elide::Right));
            }
            return;
        }
        let font = Font::semibold(11.0);
        let mut lines = text::verbatim(|| wrap(ui.ctx(), game.title(), font, image.width()));
        lines.truncate(2);
        // One line is in the middle of the room for two.
        let height = lines.len() as f32 * font.line_height();
        let top = (image.max.y + (cell.max.y - image.max.y - height) / 2.0).round();
        for (index, words) in lines.iter().enumerate() {
            let place = area(image.min.x, top + index as f32 * font.line_height(), image.width(), font.line_height());
            text::verbatim(|| text::elided(painter, place, Align2::CENTER_CENTER, words, font, s.text, Elide::Right));
        }
    }

    /// The modern interface.
    fn show_modern(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let s = style();
        let body = modern::body(ui);
        let head = area(body.min.x, body.min.y, body.width(), 34.0);
        let tab = usize::from(self.favorites_tab);
        if let Some(tab) = tab_bar(ui, head.min.x, head.min.y + 3.0, &["Browse", "Favorites"], tab) {
            self.favorites_tab = tab == 1;
        }
        let mut row = FromRight::new(head);
        if self.favorites_tab {
            let add = button("Add Favorite Game").icon(Icon::Plus).look(Look::Clear);
            if add.show(ui, row.place(156.0)).clicked() {
                core.open(AddFavorite::default());
            }
        } else {
            let place = row.place((head.width() - 190.0).clamp(160.0, 320.0));
            self.search_field(core, ui, place);
        }

        let mut line = FromRight::new(area(body.min.x, head.max.y + 10.0, body.width(), 20.0));
        switch(ui, line.place(96.0), "List view", &mut self.list_view, true, "");
        let status = if self.favorites_tab { self.count_of_favorites() } else { self.status.clone() };
        text::elided(ui.painter(), line.rest(), Align2::LEFT_CENTER, &status, LABEL, s.muted, Elide::Right);

        let list = body.with_min_y(head.max.y + 40.0);
        let mut apply = if self.favorites_tab {
            if self.favorites.is_empty() {
                empty(ui, list, Icon::Heart, "No favorite games", "Games you add here are always at hand.");
            }
            self.favorite_games(core, ui, list)
        } else {
            let applied = self.found_games(core, ui, list);
            self.page_buttons(core, ui, modern::foot(ui).min, modern::BUTTON);
            applied
        };
        self.opened = true;
        let ready = self.chosen().is_some();
        let disabled: &[usize] = if ready { &[] } else { &[0] };
        match ButtonRow::wide(&["Apply to Field", "Close"]).default(None).disabled(disabled).show(ui, 0.0, 0.0) {
            Some(0) => apply = true,
            Some(_) => return false,
            None => {}
        }
        !(apply && self.apply(core))
    }

    /// The game that can be used now.
    fn chosen(&self) -> Option<&Game> {
        if self.favorites_tab {
            return self.selected_favorite.as_ref();
        }
        self.selected.as_ref().filter(|_| self.wanted.is_none())
    }

    /// Puts the chosen game into the fields of the Accounts page. Returns whether there is one.
    fn apply(&self, core: &mut Core) -> bool {
        let Some(game) = self.chosen().cloned() else { return false };
        core.act(move |app| app.pages.accounts.set_game(&game.place_id, &game.private_server));
        true
    }
}

fn same(a: &Game, b: &Game) -> bool {
    a.place_id == b.place_id && a.private_server == b.private_server
}

fn game_menu(game: &Game, favorite: bool) -> Menu<Action> {
    let mut menu: Menu<Action> = Menu::default();
    let place_id = game.place_id.clone();
    menu.add("Copy PlaceID", Box::new(move |app: &mut App| app.core.copy(place_id)));
    let game = game.clone();
    if favorite {
        let renamed = game.clone();
        menu.add("Rename", Box::new(move |app: &mut App| app.ask_to_rename_favorite(renamed)));
        menu.add("Remove from Favorites", Box::new(move |app: &mut App| app.remove_favorite(&game)));
    } else {
        let named = game.clone();
        menu.add("Add to Favorites", Box::new(move |app: &mut App| app.save_favorite(game)));
        menu.add("Add with Own Name", Box::new(move |app: &mut App| app.core.open(AddFavorite::new(named))));
    }
    menu
}

impl Dialog for GamesSelector {
    fn title(&self) -> String {
        "Games Selector".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        if style().modern { vec2(700.0, 620.0) } else { vec2(660.0, 580.0) }
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(if style().modern { vec2(500.0, 420.0) } else { vec2(440.0, 380.0) })
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        if style().modern {
            return self.show_modern(core, ui);
        }
        let window = ui.max_rect();
        let tab = usize::from(self.favorites_tab);
        if let Some(tab) = tab_bar(ui, 16.0, 16.0, &["Browse", "Favorites"], tab) {
            self.favorites_tab = tab == 1;
        }
        let bottom = window.max.y - 48.0;
        let page = Rect::from_min_max(pos2(16.0, 45.0), pos2(window.max.x - 16.0, bottom - 10.0));
        let mut apply = if self.favorites_tab { self.favorites(core, ui, page) } else { self.browse(core, ui, page) };
        self.opened = true;

        check_box(ui, area(16.0, bottom + 8.0, 66.0, 15.0), "List View", &mut self.list_view, true, "");
        let ready = self.chosen().is_some();
        let button = dialog_button("Apply to Field").font(Font::semibold(11.0)).look(Look::Primary).enabled(ready);
        let width = button.width(ui.painter());
        let right = window.max.x - 16.0;
        apply |= button.show(ui, area(right - width, bottom, width, 32.0)).clicked();
        let close = ButtonRow::wide(&["Close"]).default(None).show(ui, right - width - 10.0, bottom);
        !(apply && self.apply(core)) && close.is_none()
    }
}

/// Saves a game with a name of the user.
#[derive(Default)]
pub struct AddFavorite {
    place_id: String,
    private_server: String,
    name: String,
    /// What is known about the game already.
    known: Game,
    wrong: bool,
    opened: bool,
}

impl AddFavorite {
    /// With the fields filled in.
    pub fn new(known: Game) -> Self {
        let (place_id, private_server) = (known.place_id.clone(), known.private_server.clone());
        Self { place_id, private_server, known, ..Self::default() }
    }

    fn game(&self) -> Game {
        let place_id = self.place_id.trim().to_owned();
        let known = if place_id == self.known.place_id { self.known.clone() } else { Game::default() };
        Game {
            place_id,
            private_server: self.private_server.trim().to_owned(),
            custom_name: self.name.trim().to_owned(),
            ..known
        }
    }
}

impl Dialog for AddFavorite {
    fn title(&self) -> String {
        "Add Favorite Game".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        let more = if self.wrong { 23.0 } else { 0.0 };
        if style().modern { modern::size(348.0, 187.0 + more) } else { vec2(380.0, 259.0 + more) }
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let s = style();
        // The modern interface has its frame around the same fields.
        let corner = if s.modern { modern::body(ui).min } else { pos2(16.0, 16.0) };
        let place = |y: f32, height: f32| area(corner.x, corner.y - 16.0 + y, 348.0, height);
        let label = |ui: &Ui, y: f32, label: &str, color| {
            text::label(ui.painter(), place(y, 15.0), Align2::LEFT_CENTER, label, LABEL, color);
        };
        let named = if s.modern { s.muted } else { s.text };
        // The name is the only thing missing when the game is known.
        let (first, ask_name) = (!self.opened, !self.known.place_id.is_empty());
        label(ui, 16.0, "Place ID", named);
        Field::new("place", &mut self.place_id)
            .placeholder("e.g. 920587237")
            .limit(20)
            .font(form::font())
            .focus(first && !ask_name)
            .show(ui, place(39.0, 34.0));
        label(ui, 81.0, "Private Server Link (Optional)", named);
        Field::new("server", &mut self.private_server)
            .placeholder("VIP Link or Link Code")
            .font(form::font())
            .show(ui, place(104.0, 34.0));
        label(ui, 146.0, "Your Name for It (Optional)", named);
        Field::new("name", &mut self.name)
            .placeholder("e.g. Farm with friends")
            .limit(LONGEST_NAME)
            .font(form::font())
            .focus(first && ask_name)
            .show(ui, place(169.0, 34.0));
        self.opened = true;
        let mut row = ButtonRow::wide(&["Add Favorite", "Cancel"]);
        row.gap = 8.0;
        let mut top = 211.0;
        if self.wrong {
            label(ui, 211.0, "Enter a numeric Place ID.", s.warning);
            top += 23.0;
        }
        match row.show(ui, 364.0, top) {
            Some(0) => {
                let game = self.game();
                if !is_place_id(&game.place_id) {
                    self.wrong = true;
                    return true;
                }
                core.act(move |app| {
                    app.save_favorite(game.clone());
                    GamesSelector::select_favorite(&mut app.core, game);
                });
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::PointerButton;

    use super::*;
    use crate::ui::headless::testing;
    use crate::ui::style::{Interface, Style, set_style};

    #[test]
    fn games_fill_the_width() {
        set_style(Style { modern: true, ..Style::clone(&style()) });
        for width in [120.0, 450.0, 652.0, 1300.0] {
            let grid = Grid::new(width, false);
            let last = grid.place(grid.columns - 1);
            assert!(last.max.x <= width && last.max.x > width - 2.0, "{width}: {last}");
            assert!(grid.place(grid.columns).min.y > last.max.y);
            assert_eq!(grid.length(grid.columns), last.max.y);
        }
        assert_eq!(Grid::new(300.0, true).columns, 1);
        assert_eq!(Grid::new(300.0, false).length(0), 0.0);
    }

    #[test]
    fn a_favorite_is_applied_in_the_modern_interface() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.app.set_interface(Interface::Modern);
        for (place_id, name) in [("1", "One"), ("2", "A name that needs two lines"), ("3", "Three")] {
            let game = Game { place_id: place_id.into(), name: name.into(), ..Game::default() };
            stage.app.core.favorites.add(game).unwrap();
        }
        let mut selector = GamesSelector::new(&mut stage.app.core);
        selector.favorites_tab = true;
        stage.app.core.open(selector);
        stage.settle();
        let window = stage.dialog();
        // The second card.
        stage.press(window, (24.0 + 170.0 + 40.0, 58.0 + 74.0 + 60.0), PointerButton::Primary);
        let (width, height) = stage.windows[&window].image().dimensions();
        stage.press(window, (width as f32 - 60.0, height as f32 - 40.0), PointerButton::Primary);
        assert!(!stage.windows.contains_key(&window));
        let ids = ["1", "2", "3"];
        assert!(ids.contains(&stage.app.pages.accounts.place_id.as_str()));
    }
}
