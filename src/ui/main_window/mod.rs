//! Title bar, navigation and the pages the user moved to their own windows.

mod modern;

use std::time::Duration;

use egui::{Align2, PointerButton, Pos2, Rect, Sense, Ui, Vec2, ViewportCommand, pos2, vec2};
use serde_json::json;

use super::app::{Action, App, Core};
use super::fonts::Font;
use super::icons::{self, Icon};
use super::pages::{Page, setup};
use super::pictures;
use super::style::{Interface, style};
use super::text;
use super::widgets::{Look, Menu, area, button, motion, resize_handle};
use super::window::{Placement, WindowKey, WindowNews, WindowRequest, WindowSpec};
use crate::core::APP_VERSION;
use crate::core::settings::Settings;
use crate::features::categories::{Categories, DEFAULT_ORDER};
use crate::say;

pub const TITLE: &str = "Roblox Account Manager";
const TITLE_BAR: f32 = 32.0;
const TAB: f32 = 34.0;
const TAB_STEP: f32 = 44.0;
/// Room between the title bar and the first tab.
const TABS_TOP: f32 = 12.0;

struct Detached {
    page: Page,
    size: Vec2,
}

/// Where the tabs of the navigation are.
struct TabPlaces {
    /// Of the first tab.
    corner: Pos2,
    width: f32,
    height: f32,
    /// From one tab to the next.
    step: f32,
    /// Only the icons are shown.
    narrow: bool,
}

/// A tab that is held down.
struct Press {
    page: Page,
    at: Pos2,
    since: f64,
    dragging: bool,
}

pub struct MainWindow {
    page: Page,
    /// When the page was opened, for its animation.
    opened_at: Option<f64>,
    size: Vec2,
    pub visible: bool,
    pub minimized: bool,
    /// Fills the screen.
    maximized: bool,
    categories: Categories,
    detached: Vec<Detached>,
    press: Option<Press>,
    nav_width: Option<f32>,
}

fn smallest(interface: Interface) -> Vec2 {
    match interface {
        Interface::Classic => vec2(760.0, 520.0),
        Interface::Modern => vec2(900.0, 560.0),
    }
}

/// Each interface remembers its own size.
fn size_setting(interface: Interface) -> &'static str {
    match interface {
        Interface::Classic => "main_window_size",
        Interface::Modern => "modern_window_size",
    }
}

fn saved_size(settings: &Settings, interface: Interface) -> Vec2 {
    let size = settings.get(size_setting(interface));
    let side = |index: usize| size.as_ref()?.get(index)?.as_f64().map(|side| side as f32);
    match (side(0), side(1)) {
        (Some(width), Some(height)) => vec2(width, height).clamp(smallest(interface), vec2(8192.0, 8192.0)),
        _ => smallest(interface) + vec2(100.0, 60.0),
    }
}

impl MainWindow {
    pub fn new(core: &Core) -> Self {
        Self {
            page: if setup::is_needed(core) { Page::Setup } else { Page::Accounts },
            opened_at: Some(f64::MIN),
            size: saved_size(&core.settings, core.appearance.interface()),
            visible: true,
            minimized: false,
            maximized: false,
            categories: Categories::load(&core.settings.load()),
            detached: Vec::new(),
            press: None,
            nav_width: None,
        }
    }

    pub fn page(&self) -> Page {
        self.page
    }

    fn is_detached(&self, page: Page) -> bool {
        self.detached.iter().any(|window| window.page == page)
    }

    /// Whether the page can be seen, in this or its own window.
    pub fn shows(&self, page: Page) -> bool {
        self.visible && (self.page == page || self.is_detached(page))
    }

    pub(super) fn windows(&self, core: &Core) -> Vec<WindowSpec> {
        let on_top = core.settings.flag("enable_topmost", false);
        let main = WindowSpec {
            key: WindowKey::Main,
            title: TITLE.into(),
            size: self.size,
            min_size: Some(smallest(core.appearance.interface())),
            resizable: true,
            framed: false,
            rounded: style().modern,
            on_top,
            visible: self.visible,
            taskbar: true,
            owner: None,
            modal: false,
            passive: false,
            placement: Placement::ScreenCenter,
        };
        let detached = self.detached.iter().map(|window| WindowSpec {
            key: WindowKey::Page(window.page),
            title: format!("{} - Roblox Account Manager", window.page.name()),
            size: window.size,
            min_size: Some(vec2(480.0, 360.0)),
            framed: true,
            placement: Placement::Over(WindowKey::Main),
            ..main.clone()
        });
        std::iter::once(main.clone()).chain(detached.collect::<Vec<_>>()).collect()
    }

    pub(super) fn first_page(&self) -> Page {
        self.tabs().first().copied().unwrap_or(Page::Accounts)
    }

    fn tabs(&self) -> Vec<Page> {
        self.categories.visible().map(Page::from_name).collect()
    }

    fn save_categories(&self, core: &Core) {
        for (key, value) in self.categories.to_settings() {
            core.save_setting(key, value);
        }
        say!("[INFO] Category layout saved.");
    }
}

/// The little window that follows the mouse while something is moved.
pub(super) fn drag_note(ui: &Ui, text: &str, font: Font, symbol: impl FnOnce(&egui::Painter, Rect)) {
    let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else { return };
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag note"));
    let painter = ui.ctx().layer_painter(layer);
    let s = style();
    let width = 8.0 + 22.0 + 8.0 + text::width(&painter, text, font).ceil() + 12.0;
    let rect = Rect::from_min_size(pointer + vec2(4.0, 4.0), vec2(width, 34.0));
    painter.rect(rect, 6.0, s.pressed, egui::Stroke::new(1.0, s.hover), egui::StrokeKind::Inside);
    symbol(&painter, area(rect.min.x + 8.0, rect.min.y + 6.0, 22.0, 22.0));
    let label = Rect::from_min_max(pos2(rect.min.x + 38.0, rect.min.y), rect.max);
    text::label(&painter, label, Align2::LEFT_CENTER, text, font, s.text);
}

impl App {
    pub(super) fn show_main(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let s = style();
        ui.painter().rect_filled(rect, 0.0, s.bg);
        let inside = if s.modern {
            self.modern_frame(ui, rect)
        } else {
            self.title_bar(ui, area(rect.min.x, rect.min.y, rect.width(), TITLE_BAR));
            let nav = self.nav_width(ui);
            let top = rect.min.y + TITLE_BAR;
            self.navigation(ui, Rect::from_min_max(pos2(rect.min.x, top), pos2(rect.min.x + nav, rect.max.y)));
            Rect::from_min_max(pos2(rect.min.x + nav, top), rect.max)
        };

        let page = self.main.page;
        let now = ui.input(|input| input.time);
        let opened_at = *self.main.opened_at.get_or_insert(now);
        let opacity = motion::fade_in(ui, (now - opened_at) as f32, 0.15);
        ui.scope(|ui| {
            ui.set_opacity(opacity);
            if self.main.is_detached(page) {
                self.placeholder(page, ui, inside);
            } else {
                let room = if s.modern { self.modern_page(page, ui, inside) } else { inside };
                self.show_page(page, ui, room);
            }
        });
        if s.modern {
            self.window_buttons(ui, inside);
        }
        let change = if self.main.maximized { Vec2::ZERO } else { resize_handle(ui, rect) };
        if change != Vec2::ZERO {
            self.main.size = (self.main.size + change).max(smallest(self.core.appearance.interface()));
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            self.pages.accounts.focus_search();
        }
    }

    pub(super) fn show_detached(&mut self, page: Page, ui: &mut Ui) {
        let rect = ui.max_rect();
        let s = style();
        ui.painter().rect_filled(rect, 0.0, s.bg);
        let room = if s.modern { self.modern_page(page, ui, rect) } else { rect };
        self.show_page(page, ui, room);
    }

    /// Shows the other arrangement of the main window, now and after the next start.
    pub fn set_interface(&mut self, interface: Interface) {
        self.core.save_setting(Interface::SETTING, interface.name());
        self.core.stop_timer("window size");
        self.core.appearance.set_interface(interface);
        self.main.size = saved_size(&self.core.settings, interface);
        self.main.nav_width = None;
        self.main.press = None;
    }

    pub fn open_page(&mut self, page: Page) {
        if self.main.page != page {
            self.main.page = page;
            self.main.opened_at = None;
        }
    }

    fn title_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let s = style();
        let drag = ui.interact(rect, ui.scope_id().with("title bar"), Sense::DRAG);
        if drag.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, s.panel);
        painter.rect_filled(area(rect.min.x, rect.max.y - 1.0, rect.width(), 1.0), 0.0, s.line);
        let icon = area(rect.min.x + 10.0, rect.min.y + 8.0, 16.0, 16.0);
        pictures::paint(painter, icon, "app", pictures::Shape::Square, pictures::app_icon);
        let title = area(rect.min.x + 34.0, rect.min.y, 300.0, TITLE_BAR);
        text::label(painter, title, Align2::LEFT_CENTER, TITLE, Font::bold(12.0), s.text);

        let small = |text, look| button(text).look(look).font(Font::regular(12.0)).padding(0.0).no_focus_ring();
        let place = |left: f32| area(rect.max.x - left, rect.min.y + 4.0, 30.0, 24.0);
        if small("-", Look::Title).show(ui, place(60.0)).clicked() {
            self.core.act(App::minimize);
        }
        if small("x", Look::Close).show(ui, place(30.0)).clicked() {
            self.core.act(App::close_main);
        }
    }

    fn nav_width(&mut self, ui: &Ui) -> f32 {
        *self.main.nav_width.get_or_insert_with(|| {
            let widths = DEFAULT_ORDER.map(|name| text::width(ui.painter(), name, Font::bold(12.0)).ceil());
            (widths.into_iter().fold(0.0, f32::max) + 64.0).max(122.0)
        })
    }

    fn navigation(&mut self, ui: &mut Ui, rect: Rect) {
        let s = style();
        let panel = ui.interact(rect, ui.scope_id().with("navigation"), Sense::CLICK);
        ui.painter().rect_filled(rect, 0.0, s.panel);
        if panel.secondary_clicked() && self.main.page != Page::Setup {
            self.panel_menu(ui);
        }
        let (left, width) = (rect.min.x + 8.0, rect.width() - 16.0);
        let corner = pos2(left, rect.min.y + TABS_TOP);
        self.tabs(ui, &TabPlaces { corner, width, height: TAB, step: TAB_STEP, narrow: false });

        let kill = button("Kill All Roblox").icon(Icon::Power).left().tip("Close every running Roblox process");
        if kill.show(ui, area(left, rect.max.y - 66.0, width, 32.0)).clicked() {
            self.core.act(App::ask_to_close_roblox);
        }
        let version = area(left, rect.max.y - 24.0, width, 12.0);
        let label = format!("Version : {APP_VERSION}");
        text::label(ui.painter(), version, Align2::LEFT_CENTER, &label, Font::regular(9.0), s.muted);
    }

    /// One button for every page. They can be moved and have a menu.
    fn tabs(&mut self, ui: &mut Ui, places: &TabPlaces) {
        let setup = self.main.page == Page::Setup;
        let tabs = if setup { vec![Page::Setup] } else { self.main.tabs() };
        for (index, page) in tabs.iter().copied().enumerate() {
            let top = places.corner.y + index as f32 * places.step;
            let place = area(places.corner.x, top, places.width, places.height);
            let checked = page == self.main.page;
            let tip = match (setup, places.narrow) {
                (true, _) => "",
                (_, true) => page.name(),
                _ => "Hold and drag to reorder, right-click for options",
            };
            let tab = button(if places.narrow { "" } else { page.name() })
                .id(("page", page))
                .look(Look::Tab(checked))
                .font(if checked { Font::bold(12.0) } else { Font::regular(12.0) })
                .icon(page.icon())
                .left()
                .tip(tip);
            let response = tab.show(ui, place);
            if setup {
                continue;
            }
            if response.secondary_clicked() {
                self.page_menu(ui, page);
            }
            if response.is_pointer_button_down_on()
                && ui.input(|input| input.pointer.button_pressed(PointerButton::Primary))
            {
                let at = ui.input(|input| input.pointer.latest_pos()).unwrap_or(place.min);
                let since = ui.input(|input| input.time);
                self.main.press = Some(Press { page, at, since, dragging: false });
            }
            let dragged = self.main.press.as_ref().is_some_and(|press| press.dragging);
            if response.clicked() && !dragged {
                // Afterwards, so a field on the page notices that it is left.
                self.core.act(move |app| app.open_page(page));
            }
        }
        self.drag_tab(ui, &tabs, places);
    }

    /// Moves a tab that is held down for a moment.
    fn drag_tab(&mut self, ui: &Ui, tabs: &[Page], places: &TabPlaces) {
        const HOLD: f64 = 0.35;
        const SLOP: f32 = 8.0;
        let Some(press) = &mut self.main.press else { return };
        let (pointer, down, now) =
            ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down(), input.time));
        let pointer = pointer.unwrap_or(press.at);
        let moved = (pointer.x - press.at.x).abs() + (pointer.y - press.at.y).abs();
        if !press.dragging && down {
            if moved > SLOP {
                if press.page == self.main.page {
                    press.dragging = true;
                } else {
                    self.main.press = None;
                    return;
                }
            } else if now - press.since >= HOLD {
                press.dragging = true;
            } else {
                ui.ctx().request_repaint_after_secs((HOLD - (now - press.since)) as f32);
            }
        }
        let page = press.page;
        if !press.dragging {
            if !down {
                self.main.press = None;
            }
            return;
        }
        let first = places.corner.y;
        let middle = |index: usize| first + index as f32 * places.step + places.height / 2.0;
        let target = (0..tabs.len()).find(|index| pointer.y < middle(*index)).unwrap_or(tabs.len());
        if down {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            // In the middle between two tabs.
            let y = first + target as f32 * places.step - (places.step - places.height) / 2.0 - 1.0;
            ui.painter().rect_filled(area(places.corner.x, y, places.width, 2.0), 0.0, style().accent);
            drag_note(ui, page.name(), Font::semibold(12.0), |painter, slot| {
                let at = slot.center() - Vec2::splat(icons::SIZE / 2.0);
                page.icon().paint(painter, at, icons::SIZE, style().text);
            });
            ui.ctx().request_repaint();
            return;
        }
        self.main.press = None;
        if moved <= SLOP {
            // Held without moving is a slow click.
            self.open_page(page);
            return;
        }
        let before = tabs.get(target).copied();
        let from = tabs.iter().position(|tab| *tab == page);
        if before == Some(page) || from == target.checked_sub(1) {
            return;
        }
        self.main.categories.move_before(page.name(), before.map(Page::name));
        self.main.save_categories(&self.core);
    }

    fn category_entries(&self, menu: &mut Menu<Action>) {
        let hidden: Vec<&'static str> = self.main.categories.hidden().collect();
        if !hidden.is_empty() {
            let mut names = Menu::default();
            for name in &hidden {
                let name = *name;
                names.add(name, show_categories(vec![name]));
            }
            if hidden.len() > 1 {
                names.line();
                names.add("Show All", show_categories(hidden));
            }
            menu.sub("Show Category", names);
        }
        menu.line();
        let reset: Action = Box::new(|app| {
            app.main.categories = Categories::default();
            app.main.save_categories(&app.core);
        });
        menu.add("Set to Default", reset).enabled(self.main.categories != Categories::default());
    }

    fn panel_menu(&mut self, ui: &Ui) {
        let Some(at) = ui.input(|input| input.pointer.latest_pos()) else { return };
        let mut menu = Menu::default();
        self.category_entries(&mut menu);
        self.core.open_menu(at, menu);
    }

    fn page_menu(&mut self, ui: &Ui, page: Page) {
        let Some(at) = ui.input(|input| input.pointer.latest_pos()) else { return };
        let mut menu: Menu<Action> = Menu::default();
        if self.main.is_detached(page) {
            menu.add("Show Window", Box::new(move |app: &mut App| app.show_page_window(page)));
            menu.add("Reattach to Main Window", Box::new(move |app: &mut App| app.reattach(page)));
        } else {
            menu.add("Open in New Window", Box::new(move |app: &mut App| app.detach(page)));
        }
        menu.line();
        let hide: Action = Box::new(move |app| {
            app.main.categories.set_visible(page.name(), false);
            app.main.save_categories(&app.core);
            if app.main.page == page
                && let Some(first) = app.main.tabs().first().copied()
            {
                app.open_page(first);
            }
        });
        let last = self.main.tabs().len() <= 1;
        menu.add(format!("Hide {}", page.name()), hide).enabled(!last);
        self.category_entries(&mut menu);
        self.core.open_menu(at, menu);
    }

    /// Shows a page in its own window.
    pub fn detach(&mut self, page: Page) {
        if self.main.is_detached(page) {
            return self.show_page_window(page);
        }
        let nav = self.main.nav_width.unwrap_or(175.0);
        let size = vec2((self.main.size.x - nav).max(640.0), (self.main.size.y - TITLE_BAR).max(520.0));
        self.main.detached.push(Detached { page, size });
        say!("[INFO] Opened {} in a separate window", page.name());
    }

    fn reattach(&mut self, page: Page) {
        let count = self.main.detached.len();
        self.main.detached.retain(|window| window.page != page);
        if self.main.detached.len() < count {
            say!("[INFO] Reattached {} to the main window", page.name());
        }
    }

    fn show_page_window(&mut self, page: Page) {
        self.core.request(WindowKey::Page(page), WindowRequest::Focus);
    }

    fn placeholder(&mut self, page: Page, ui: &mut Ui, rect: Rect) {
        let label = format!("{} is open in another window.", page.name());
        let middle = rect.center().y.floor();
        let line = area(rect.min.x, middle - 27.0, rect.width(), 15.0);
        text::label(ui.painter(), line, Align2::CENTER_CENTER, &label, Font::regular(11.0), style().muted);
        let show = button("Show Window").padding(10.0);
        let back = button("Reattach").padding(10.0);
        let (first, second) = (show.width(ui.painter()), back.width(ui.painter()));
        let left = (rect.center().x - (first + second + 8.0) / 2.0).floor();
        if show.show(ui, area(left, middle - 4.0, first, 32.0)).clicked() {
            self.core.act(move |app| app.show_page_window(page));
        }
        if back.show(ui, area(left + first + 8.0, middle - 4.0, second, 32.0)).clicked() {
            self.core.act(move |app| app.reattach(page));
        }
    }

    pub(super) fn main_window_news(&mut self, key: WindowKey, news: WindowNews) {
        match (key, news) {
            (WindowKey::Main, WindowNews::CloseRequested) => self.close_main(),
            (WindowKey::Page(page), WindowNews::CloseRequested) => self.reattach(page),
            (WindowKey::Main, WindowNews::Resized(size)) => {
                self.main.size = size;
                self.main.minimized = false;
                if self.main.maximized {
                    return self.core.stop_timer("window size");
                }
                self.core.restart_timer("window size", Duration::from_millis(400), |app| {
                    let size = app.main.size;
                    let size = json!([size.x.round() as i64, size.y.round() as i64]);
                    app.core.save_setting(size_setting(app.core.appearance.interface()), size);
                });
            }
            (WindowKey::Main, WindowNews::Minimized(minimized)) => self.main.minimized = minimized,
            (WindowKey::Main, WindowNews::Maximized(maximized)) => self.main.maximized = maximized,
            (WindowKey::Page(page), WindowNews::Resized(size)) => {
                if let Some(window) = self.main.detached.iter_mut().find(|window| window.page == page) {
                    window.size = size;
                }
            }
            _ => {}
        }
    }

    fn minimize(&mut self) {
        self.core.request(WindowKey::Main, WindowRequest::Minimize);
    }

    fn toggle_maximized(&mut self) {
        self.core.request(WindowKey::Main, WindowRequest::ToggleMaximized);
    }

    pub(super) fn bring_to_front(&mut self) {
        self.core.request(WindowKey::Main, WindowRequest::Focus);
    }
}

fn show_categories(names: Vec<&'static str>) -> Action {
    Box::new(move |app| {
        for name in names {
            app.main.categories.set_visible(name, true);
        }
        app.main.save_categories(&app.core);
    })
}
