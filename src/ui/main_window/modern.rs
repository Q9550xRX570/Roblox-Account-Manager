//! The modern arrangement of the main window: round panels with a menu at the left, the
//! page and a bar at the bottom.

use egui::{Align2, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, ViewportCommand, pos2};

use super::{TITLE, TabPlaces};
use crate::core::APP_VERSION;
use crate::ui::app::App;
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::Page;
use crate::ui::pictures;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Look, area, button};

/// Room between the panels and around them.
const GAP: f32 = 8.0;
const RADIUS: f32 = 12.0;
const MENU: f32 = 204.0;
/// Width of the menu with only the icons.
const NARROW: f32 = 56.0;
const BAR: f32 = 68.0;
/// Height of the name of the page, the window can be moved with it.
const HEAD: f32 = 46.0;
const NARROW_MENU: &str = "narrow_menu";

fn panel(ui: &Ui, rect: Rect) {
    let s = style();
    ui.painter().rect(rect, RADIUS, s.panel, Stroke::new(1.0, s.line), StrokeKind::Inside);
}

impl App {
    /// Paints everything around the page. Returns the panel of the page.
    pub(super) fn modern_frame(&mut self, ui: &mut Ui, window: Rect) -> Rect {
        let inner = window.shrink(GAP);
        // Only the head moves the window. Anywhere else a drag can be meant for an account.
        let head = window.with_max_y(inner.min.y + HEAD);
        let drag = ui.interact(head, ui.scope_id().with("head"), Sense::DRAG);
        if drag.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        // Until the encryption was chosen there is nothing to start.
        let has_bar = self.main.page != Page::Setup;
        let bottom = if has_bar { inner.max.y - BAR - GAP } else { inner.max.y };
        let narrow = self.core.settings.flag(NARROW_MENU, false);
        let width = if narrow { NARROW } else { MENU };
        self.main.nav_width = Some(width);
        self.side_menu(ui, area(inner.min.x, inner.min.y, width, bottom - inner.min.y), narrow);

        let page = Rect::from_min_max(pos2(inner.min.x + width + GAP, inner.min.y), pos2(inner.max.x, bottom));
        panel(ui, page);
        if has_bar {
            let bar = Rect::from_min_max(pos2(inner.min.x, inner.max.y - BAR), inner.max);
            panel(ui, bar);
            self.pages.accounts.launch_bar(&mut self.core, ui, bar);
        }
        page
    }

    /// Paints the name of a page at the top of its panel. Returns the room of the page.
    pub(super) fn modern_page(&self, page: Page, ui: &Ui, rect: Rect) -> Rect {
        let title = area(rect.min.x + 24.0, rect.min.y + 13.0, rect.width() - 48.0, 32.0);
        text::label(ui.painter(), title, Align2::LEFT_CENTER, page.name(), Font::bold(23.0), style().text);
        // The pages use the room next to their name as well.
        rect.shrink(1.0)
    }

    /// The buttons of the window. Painted after the page, they are above it.
    pub(super) fn window_buttons(&mut self, ui: &mut Ui, page: Rect) {
        let s = style();
        let place = area(page.max.x - 14.0 - 94.0, page.min.y + 12.0, 94.0, 28.0);
        ui.painter().rect(place, 14.0, s.input, Stroke::new(1.0, s.line), StrokeKind::Inside);
        let small = |icon, look| button("").icon(icon).look(look).radius(12.0).no_focus_ring();
        let left = area(place.min.x + 2.0, place.min.y + 2.0, 30.0, 24.0);
        if small(Icon::Minimize, Look::Title).id("minimize").show(ui, left).clicked() {
            self.core.act(App::minimize);
        }
        let middle = area(place.min.x + 32.0, place.min.y + 2.0, 30.0, 24.0);
        let (icon, hint) = if self.main.maximized { (Icon::Restore, "Restore") } else { (Icon::Maximize, "Maximize") };
        if small(icon, Look::Title).id("maximize").tip(hint).show(ui, middle).clicked() {
            self.core.act(App::toggle_maximized);
        }
        let right = area(place.min.x + 62.0, place.min.y + 2.0, 30.0, 24.0);
        if small(Icon::Close, Look::Close).id("close").show(ui, right).clicked() {
            self.core.act(App::close_main);
        }
    }

    fn side_menu(&mut self, ui: &mut Ui, rect: Rect, narrow: bool) {
        let s = style();
        panel(ui, rect);
        let click = ui.interact(rect, ui.scope_id().with("navigation"), Sense::CLICK);
        if click.secondary_clicked() && self.main.page != Page::Setup {
            self.panel_menu(ui);
        }
        let icon = area(rect.min.x + if narrow { 18.0 } else { 16.0 }, rect.min.y + 16.0, 20.0, 20.0);
        pictures::paint(ui.painter(), icon, "app", pictures::Shape::Square, pictures::app_icon);
        if !narrow {
            let name = Rect::from_min_max(pos2(icon.max.x + 9.0, icon.min.y), pos2(rect.max.x - 6.0, icon.max.y));
            let elide = text::Elide::Right;
            text::elided(ui.painter(), name, Align2::LEFT_CENTER, TITLE, Font::semibold(12.0), s.text, elide);
        }

        let (left, width) = (rect.min.x + 8.0, rect.width() - 16.0);
        self.tabs(ui, &TabPlaces { corner: pos2(left, rect.min.y + 54.0), width, height: 36.0, step: 40.0, narrow });

        let name = if narrow { "" } else { "Kill All Roblox" };
        let kill = button(name).id("kill").icon(Icon::Power).look(Look::Tab(false)).font(Font::regular(12.0));
        let kill = kill.left().tip("Close every running Roblox process");
        if kill.show(ui, area(left, rect.max.y - 80.0, width, 36.0)).clicked() {
            self.core.act(App::ask_to_close_roblox);
        }
        let place = if narrow { left } else { rect.max.x - 8.0 - 40.0 };
        let tip = if narrow { "Show the names" } else { "Show only the icons" };
        let toggle = button("").id("narrow").icon(Icon::Sidebar).look(Look::Tab(false)).tip(tip);
        if toggle.show(ui, area(place, rect.max.y - 40.0, 40.0, 32.0)).clicked() {
            self.core.save_setting(NARROW_MENU, !narrow);
        }
        if !narrow {
            let version = area(left + 9.0, rect.max.y - 40.0, width - 50.0, 32.0);
            let label = format!("Version {APP_VERSION}");
            text::label(ui.painter(), version, Align2::LEFT_CENTER, &label, Font::regular(10.0), s.muted);
        }
    }
}
