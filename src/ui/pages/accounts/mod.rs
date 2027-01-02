//! The account list and everything that can be started from it.

mod cells;
mod modern;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use egui::{Align2, Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

use cells::Cells;

use crate::accounts::encryption::Method;
use crate::accounts::list;
use crate::core::Settings;
use crate::features::activity::Usage;
use crate::features::games::Game;
use crate::features::limits;
use crate::features::roblox_plus::{SHOWS_PLUS, SHOWS_PREMIUM};
use crate::ui::account_row::{AccountRow, SMALL, paint_avatar};
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::main_window::drag_note;
use crate::ui::pictures;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{
    Field, Look, Menu, SCROLL_BAR, Scroll, SplitButton, area, button, clipped, combo_field, list_frame, pointer_over,
    strip, tick, tip,
};

const RIGHT_PANEL: f32 = 208.0;
const TICK_TIP: &str = "Show a box at every account, a click adds it to the selection.\n\
    The mouse always selects: draw a frame, or use Ctrl and Shift.";
/// Room for the box in front of an account in the classic list.
const TICK_ROOM: f32 = 22.0;
/// The Discord server of this program. The logo is only shown when there is one.
const DISCORD: Option<&str> = None;
/// Favorites in the menu of the heart. More would not fit into small windows.
const MOST_FAVORITES: usize = 15;

/// What a row of the list shows.
#[derive(Clone, Debug)]
struct Row {
    name: String,
    note: String,
    user_id: String,
    /// The name of its group, or nothing.
    group: String,
    plus: bool,
    premium: bool,
    flagged: bool,
}

impl Row {
    /// The badge of the membership and its name. Who has both only shows Plus, like on the website.
    fn badge(&self, core: &Core) -> Option<(Icon, &'static str)> {
        if self.plus {
            return core.settings.flag(SHOWS_PLUS, true).then_some((Icon::RobloxPlus, "Roblox Plus"));
        }
        let shown = self.premium && core.settings.flag(SHOWS_PREMIUM, true);
        shown.then_some((Icon::RobloxPremium, "Roblox Premium"))
    }
}

struct Press {
    /// Nothing between the accounts and below them.
    name: Option<String>,
    /// In the contents of the list, which can be scrolled meanwhile.
    at: Vec2,
    since: f64,
    /// The press landed on something that was selected already.
    on_selection: bool,
    /// Ctrl or Shift was held, or the boxes are shown.
    selecting: bool,
    dragging: bool,
    /// A frame follows the mouse and selects what it touches.
    sweeping: bool,
    /// What the frame adds to.
    before: Vec<String>,
}

#[derive(PartialEq, Clone, Default)]
struct RowsKey {
    accounts: u64,
    groups: u64,
    search: String,
    group: Option<String>,
}

pub struct AccountsPage {
    pub search: String,
    pub group: Option<String>,
    rows: Rc<Vec<Row>>,
    rows_key: Option<RowsKey>,
    group_names: Vec<String>,
    selected: Vec<String>,
    current: Option<String>,
    anchor: Option<String>,
    reveal: Option<usize>,
    press: Option<Press>,
    focus_search: bool,
    /// Every account has a box, and a click adds it to the selection or takes it out.
    pub ticking: bool,

    pub place_id: String,
    pub private_server: String,
    /// Whose game is joined, when the button joins a user.
    pub user: String,
    /// The inputs whose game is shown in `game_name`.
    game_of: Option<(String, String)>,
    game_name: String,

    recent: Vec<Game>,
    recent_key: Option<(u64, u64, i64)>,
    recent_selected: Option<usize>,

    /// Accounts that play right now.
    pub activity: HashMap<String, Usage>,
}

impl AccountsPage {
    pub fn new(core: &Core) -> Self {
        Self {
            search: String::new(),
            group: None,
            rows: Rc::default(),
            rows_key: None,
            group_names: Vec::new(),
            selected: Vec::new(),
            current: None,
            anchor: None,
            reveal: None,
            press: None,
            focus_search: false,
            ticking: false,
            place_id: core.settings.text("last_place_id"),
            private_server: core.settings.text("last_private_server"),
            user: core.recent_users.list().into_iter().next().unwrap_or_default(),
            game_of: None,
            game_name: String::new(),
            recent: Vec::new(),
            recent_key: None,
            recent_selected: None,
            activity: HashMap::new(),
        }
    }

    pub fn focus_search(&mut self) {
        self.focus_search = true;
    }

    /// Selected accounts in the order of the list.
    pub fn selection(&mut self, core: &Core) -> Vec<String> {
        self.update_rows(core);
        self.selected.clone()
    }

    fn update_rows(&mut self, core: &Core) {
        let key = RowsKey {
            accounts: core.store.version(),
            groups: core.groups.version(),
            search: self.search.trim().to_owned(),
            group: self.group.clone(),
        };
        if self.rows_key.as_ref() == Some(&key) {
            return;
        }
        self.group_names = core.groups.names();
        let accounts = core.store.accounts();
        let assignments = core.groups.assignments();
        let shown = accounts.iter().filter(|account| {
            let group = assignments.get(&account.username);
            (self.group.is_none() || group == self.group.as_ref())
                && list::matches(account, group.map(String::as_str), &key.search)
        });
        let rows: Vec<Row> = shown
            .map(|account| Row {
                name: account.username.clone(),
                note: account.note.clone(),
                user_id: account.user_id.clone(),
                group: assignments.get(&account.username).cloned().unwrap_or_default(),
                plus: account.roblox_plus == Some(true),
                premium: account.roblox_premium == Some(true),
                flagged: account.cookie_valid == Some(false),
            })
            .collect();
        self.selected.retain(|name| rows.iter().any(|row| row.name == *name));
        let current_is_visible =
            self.current.as_ref().is_some_and(|current| rows.iter().any(|row| row.name == *current));
        if !current_is_visible {
            self.current = rows.first().map(|row| row.name.clone());
            self.anchor.clone_from(&self.current);
            self.selected = self.current.iter().cloned().collect();
        }
        self.rows = Rc::new(rows);
        self.rows_key = Some(key);
        self.sort_selection();
    }

    fn sort_selection(&mut self) {
        let position = |name: &String| self.rows.iter().position(|row| row.name == *name);
        self.selected.sort_by_key(position);
        self.selected.dedup();
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        self.update_rows(core);
        if style().modern {
            return self.cards(core, ui, rect);
        }
        let split = rect.max.x - RIGHT_PANEL;
        self.center(core, ui, Rect::from_min_max(rect.min, pos2(split, rect.max.y)));
        self.right(core, ui, Rect::from_min_max(pos2(split, rect.min.y), rect.max));
    }

    fn center(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let left = rect.min.x + 10.0;
        let width = rect.width() - 20.0;
        let top = rect.min.y;
        let title = area(left, top + 10.0, width, 17.0);
        text::label(ui.painter(), title, Align2::LEFT_CENTER, "Account List", Font::bold(13.0), s.text);
        let (label, color) = match core.store.encryption_method() {
            Method::Hardware => ("[HARDWARE ENCRYPTED]", Color32::from_rgb(0x90, 0xEE, 0x90)),
            Method::Password => ("[PASSWORD ENCRYPTED]", Color32::from_rgb(0x87, 0xCE, 0xEB)),
            Method::None => ("[NOT ENCRYPTED]", Color32::from_rgb(0xFF, 0xB6, 0xC1)),
        };
        text::label(ui.painter(), title, Align2::RIGHT_CENTER, label, Font::bold(32.0 / 3.0), color);

        let field = Field::new("search", &mut self.search)
            .placeholder("Search accounts (Ctrl+F)")
            .clear_button()
            .focus(self.focus_search)
            .select_all(self.focus_search);
        self.focus_search = false;
        let response = field.show(ui, area(left, top + 35.0, width, 34.0));
        self.clear_with_escape(ui, &response);

        let several = button("Multi-Select").font(Font::regular(10.0)).padding(8.0).tip(TICK_TIP);
        let several = several.look(Look::GroupTab(self.ticking));
        let room = several.width(ui.painter());
        if several.show(ui, area(left + width - room, top + 81.0, room, 22.0)).clicked() {
            self.ticking = !self.ticking;
        }
        self.group_tabs(core, ui, area(left, top + 77.0, width - room - 6.0, 30.0));
        let bottom = rect.max.y - 10.0 - 36.0;
        let list = Rect::from_min_max(pos2(left, top + 115.0), pos2(left + width, bottom - 8.0));
        let list = list_frame(ui, list);
        self.list(core, ui, list);

        let add = SplitButton { text: "Add Account", icon: Icon::Plus, primary: false, tip: "" };
        let pressed = add.show(ui, area(left, bottom, width - 92.0, 36.0));
        if pressed.clicked {
            core.act(|app| app.add_account(String::new()));
        }
        if let Some(at) = pressed.menu {
            core.open_menu(at, Self::import_menu());
        }
        let remove = button("Remove").icon(Icon::Trash).font(Font::regular(12.0));
        if remove.show(ui, area(left + width - 86.0, bottom, 86.0, 36.0)).clicked() {
            core.act(App::ask_to_remove_accounts);
        }
    }

    /// Escape empties the search. It has also taken the keyboard from the field, which gets it back.
    fn clear_with_escape(&mut self, ui: &Ui, field: &egui::Response) {
        let escape = |input: &mut egui::InputState| input.consume_key(egui::Modifiers::NONE, Key::Escape);
        if field.lost_focus() && !self.search.is_empty() && ui.input_mut(escape) {
            self.search.clear();
            field.request_focus();
        }
    }

    /// Other ways to add accounts.
    fn import_menu() -> Menu<Action> {
        let mut menu: Menu<Action> = Menu::default();
        menu.add("Import Cookie", Box::new(App::ask_for_cookies));
        menu.add("Import User:Pass", Box::new(App::ask_for_passwords));
        menu.add("Bitwarden", Box::new(App::open_bitwarden));
        menu.add("Javascript", Box::new(App::ask_for_javascript));
        menu
    }

    /// What the button that joins does, and the presets.
    fn join_menu(core: &Core) -> Menu<Action> {
        let mut menu: Menu<Action> = Menu::default();
        if core.launcher.is_busy() {
            menu.add("Stop Launching", Box::new(App::stop_launching));
            if core.same_server.is_running() {
                menu.add("Show Progress", Box::new(App::show_same_server));
            }
            menu.line();
        }
        let current = JoinMode::load(&core.settings);
        for mode in JoinMode::ALL {
            let pick = move |app: &mut App| app.core.save_setting(JoinMode::SETTING, mode.key());
            menu.add(mode.name(), Box::new(pick)).checked(mode == current);
        }
        menu.line();
        let presets = core.presets.list();
        let (mut launch, mut shortcut, mut delete): (Menu<Action>, Menu<Action>, Menu<Action>) = Default::default();
        for preset in &presets {
            let label = format!("{} ({})", preset.name, preset.accounts.len());
            let (name, linked, other) = (preset.name.clone(), preset.name.clone(), preset.name.clone());
            shortcut.add(label.clone(), Box::new(move |app: &mut App| app.create_preset_shortcut(linked))).name();
            launch.add(label.clone(), Box::new(move |app: &mut App| app.launch_preset(&name))).name();
            delete.add(label, Box::new(move |app: &mut App| app.ask_to_delete_preset(other))).name();
        }
        if !presets.is_empty() {
            menu.sub("Launch Preset", launch);
        }
        menu.add("Save as Preset", Box::new(App::ask_to_save_preset));
        if !presets.is_empty() {
            menu.add("Schedule", Box::new(App::open_schedule));
            menu.sub("Create Desktop Shortcut", shortcut);
            menu.sub("Delete Preset", delete);
        }
        menu
    }

    /// Fills in a user that was joined before.
    fn users_menu(core: &Core) -> Menu<Action> {
        let (mut menu, mut remove): (Menu<Action>, Menu<Action>) = Default::default();
        let users = core.recent_users.list();
        for name in &users {
            let (picked, removed) = (name.clone(), name.clone());
            menu.add(name.clone(), Box::new(move |app: &mut App| app.pages.accounts.user = picked)).name();
            remove.add(name.clone(), Box::new(move |app: &mut App| app.delete_recent_user(&removed))).name();
        }
        if users.is_empty() {
            menu.add("No recent users", Box::new(|_: &mut App| {})).enabled(false);
        } else {
            menu.line();
            menu.sub("Remove from Recent Users", remove);
        }
        menu
    }

    fn group_tabs(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let mut tabs: Vec<(Option<&str>, f32)> = Vec::new();
        let modern = style().modern;
        let (font, height) = if modern { (Font::regular(11.0), 28.0) } else { (Font::regular(10.0), 22.0) };
        let padding = if modern { 12.0 } else { 8.0 };
        let names = std::iter::once(None).chain(self.group_names.iter().map(|name| Some(name.as_str())));
        for name in names {
            let tab = button(name.unwrap_or("All")).font(font).padding(padding);
            let width = if name.is_some() { text::verbatim(|| tab.width(ui.painter())) } else { tab.width(ui.painter()) };
            tabs.push((name, width));
        }
        let length = tabs.iter().map(|(_, width)| width + 4.0).sum::<f32>() + height + 2.0;
        let mut picked = None;
        let mut menu_for = None;
        strip(ui, "groups", rect, vec2(length, height), |ui, corner| {
            let mut x = corner.x;
            for (name, width) in &tabs {
                let tab = button(name.unwrap_or("All"))
                    .id(("group", name))
                    .look(Look::GroupTab(self.group.as_deref() == *name))
                    .font(font);
                let place = area(x, corner.y, *width, height);
                let response = if name.is_some() { text::verbatim(|| tab.show(ui, place)) } else { tab.show(ui, place) };
                if response.clicked() {
                    picked = Some(name.map(str::to_owned));
                }
                if response.secondary_clicked()
                    && let Some(name) = name
                {
                    menu_for = Some((*name).to_owned());
                }
                x += width + 4.0;
            }
            let add = button("+").look(Look::GroupTab(false)).font(font).padding(0.0).tip("Create new group");
            if add.show(ui, area(x, corner.y, height + 2.0, height)).clicked() {
                core.act(App::ask_for_new_group);
            }
        });
        if let Some(group) = picked {
            self.group = group;
        }
        if let Some(name) = menu_for
            && let Some(at) = ui.input(|input| input.pointer.latest_pos())
        {
            let mut menu: Menu<Action> = Menu::default();
            let other = name.clone();
            menu.add("Rename", Box::new(move |app: &mut App| app.ask_to_rename_group(name)));
            menu.add("Delete", Box::new(move |app: &mut App| app.ask_to_delete_group(other)));
            core.open_menu(at, menu);
        }
    }

    /// The accounts, as cards in the modern interface.
    fn list(&mut self, core: &mut Core, ui: &mut Ui, inner: Rect) {
        let rows = self.rows.clone();
        let s = style();
        if rows.is_empty() {
            let message = if self.search.trim().is_empty() {
                "No accounts, use 'Add Account' to add one."
            } else {
                "No accounts match your search."
            };
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            clipped(ui, "empty", inner, |ui| {
                text::label(ui.painter(), line, Align2::LEFT_CENTER, message, SMALL, s.muted);
            });
            return;
        }
        let id = ui.scope_id().with("account list");
        let response = ui.interact(inner, id, Sense::click());
        let cards = Cells::cards(inner.width() - SCROLL_BAR, rows.len());
        let length = if s.modern { cards.height() } else { Cells::list(0.0, rows.len()).height() };
        // Not while the mouse still selects, it would cover what is below it.
        let bar = (self.selected.len() > 1 && self.press.is_none()).then(|| bar_place(inner));
        // The last account can be scrolled out from under the bar.
        let length = if self.selected.len() > 1 { length + inner.max.y - bar_place(inner).min.y } else { length };
        let mut scroll = Scroll::vertical(ui, "accounts", inner, length);
        let cells = if s.modern { cards } else { Cells::list(scroll.view.width(), rows.len()) };
        if let Some(index) = self.reveal.take() {
            let (top, height) = cells.row(index);
            scroll.reveal(top, height);
        }
        let cells = cells.at(scroll.origin());
        self.keys(core, ui, id, cells.columns);
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let on_bar = bar.zip(pointer).is_some_and(|(bar, at)| bar.contains(at));
        if !on_bar {
            self.mouse(core, ui, &rows, &scroll, &cells, id);
        }
        if response.secondary_clicked()
            && !on_bar
            && let Some(at) = response.interact_pointer_pos()
            && let Some(row) = cells.hit(at).map(|index| &rows[index])
            && scroll.view.contains(at)
        {
            ui.memory_mut(|memory| memory.request_focus(id));
            if !self.selected.contains(&row.name) {
                self.select_only(&row.name);
            }
            self.account_menu(core, at, &row.name);
        }

        let activity = core.settings.flag("presence_indicator", false);
        let several = self.ticking;
        clipped(ui, "accounts", scroll.view, |ui| {
            let first = cells.nearest(scroll.view.min);
            for (index, row) in rows.iter().enumerate().skip(first) {
                let place = cells.place(index);
                if place.min.y > scroll.view.max.y {
                    break;
                }
                let selected = self.selected.contains(&row.name);
                let usage = activity.then(|| self.activity.get(&row.name)).flatten();
                if s.modern {
                    modern::paint_card(core, ui, place, row, selected, several, usage);
                } else {
                    paint_row(core, ui, place, row, selected, several, usage);
                }
            }
            self.drop_mark(ui, &cells);
            self.frame_mark(ui, &scroll);
        });
        scroll.finish(ui);
        if let Some(bar) = bar {
            self.send_bar(core, ui, bar);
        }
    }

    fn select_only(&mut self, name: &str) {
        self.selected = vec![name.to_owned()];
        self.current = Some(name.to_owned());
        self.anchor = Some(name.to_owned());
    }

    /// Selects everything between the anchor and a row.
    fn select_range(&mut self, name: &str) {
        let position = |name: &str| self.rows.iter().position(|row| row.name == name);
        let end = position(name).unwrap_or(0);
        let start = self.anchor.as_deref().and_then(position).unwrap_or(end);
        self.selected =
            self.rows[start.min(end)..=start.max(end)].iter().map(|row| row.name.clone()).collect();
        self.current = Some(name.to_owned());
    }

    fn toggle(&mut self, name: &str) {
        if let Some(index) = self.selected.iter().position(|selected| selected == name) {
            self.selected.remove(index);
        } else {
            self.selected.push(name.to_owned());
        }
        self.current = Some(name.to_owned());
        self.anchor = Some(name.to_owned());
        self.sort_selection();
    }

    fn keys(&mut self, core: &Core, ui: &Ui, id: egui::Id, columns: usize) {
        if !ui.memory(|memory| memory.has_focus(id)) || core.menu_is_open() {
            return;
        }
        ui.memory_mut(|memory| {
            let filter =
                egui::EventFilter { vertical_arrows: true, horizontal_arrows: columns > 1, ..Default::default() };
            memory.set_focus_lock_filter(id, filter);
        });
        let last = self.rows.len().saturating_sub(1);
        let current = self
            .current
            .as_ref()
            .and_then(|name| self.rows.iter().position(|row| row.name == *name))
            .unwrap_or(0);
        let (target, shift, all) = ui.input(|input| {
            let pressed = |key| input.key_pressed(key);
            let up = |rows: usize| current - rows.min(current / columns) * columns;
            let target = if pressed(Key::ArrowDown) {
                Some(current + columns)
            } else if pressed(Key::ArrowUp) {
                Some(up(1))
            } else if pressed(Key::ArrowRight) && columns > 1 {
                Some(current + 1)
            } else if pressed(Key::ArrowLeft) && columns > 1 {
                Some(current.saturating_sub(1))
            } else if pressed(Key::PageDown) {
                Some(current + 10 * columns)
            } else if pressed(Key::PageUp) {
                Some(up(10))
            } else if pressed(Key::Home) {
                Some(0)
            } else if pressed(Key::End) {
                Some(last)
            } else {
                None
            };
            (target, input.modifiers.shift, input.modifiers.command && pressed(Key::A))
        });
        if all {
            self.selected = self.rows.iter().map(|row| row.name.clone()).collect();
        }
        if let Some(target) = target {
            let target = target.min(last);
            let name = self.rows[target].name.clone();
            if shift {
                self.select_range(&name);
            } else {
                self.select_only(&name);
            }
            self.reveal = Some(target);
        }
    }

    fn mouse(
        &mut self,
        core: &mut Core,
        ui: &Ui,
        rows: &[Row],
        scroll: &Scroll,
        cells: &Cells,
        id: egui::Id,
    ) {
        const HOLD: f64 = 0.2;
        const SLOP: f32 = 8.0;
        let (pointer, pressed, down, now, modifiers) = ui.input(|input| {
            (
                input.pointer.latest_pos(),
                input.pointer.button_pressed(PointerButton::Primary),
                input.pointer.primary_down(),
                input.time,
                input.modifiers,
            )
        });
        let Some(pointer) = pointer else { return };
        let origin = scroll.origin();
        if pressed && pointer_over(ui, scroll.view) && !core.menu_is_open() {
            ui.memory_mut(|memory| memory.request_focus(id));
            let name = cells.hit(pointer).map(|index| rows[index].name.clone());
            let on_selection = name.as_ref().is_some_and(|name| self.selected.contains(name));
            let selecting = self.ticking || modifiers.command || modifiers.shift;
            let before = if selecting { self.selected.clone() } else { Vec::new() };
            match &name {
                Some(name) if modifiers.shift => self.select_range(name),
                Some(name) if selecting => self.toggle(name),
                Some(name) if on_selection => self.current = Some(name.clone()),
                Some(name) => self.select_only(name),
                None if !selecting => self.selected.clear(),
                None => {}
            }
            let (at, since) = (pointer - origin, now);
            self.press =
                Some(Press { name, at, since, on_selection, selecting, dragging: false, sweeping: false, before });
            return;
        }
        let Some(press) = &mut self.press else { return };
        let way = pointer - origin - press.at;
        let moved = way.x.abs() + way.y.abs();
        if down && !press.dragging && !press.sweeping {
            let can_drag = press.name.is_some() && !press.selecting;
            if moved > SLOP {
                press.dragging = can_drag && press.on_selection;
                press.sweeping = !press.dragging;
            } else if can_drag && now - press.since >= HOLD {
                press.dragging = true;
            } else if can_drag {
                ui.ctx().request_repaint_after_secs((HOLD - (now - press.since)) as f32);
            }
        }
        if !down {
            let Some(press) = self.press.take() else { return };
            // The bar for the selection can be shown now.
            ui.ctx().request_repaint();
            if press.dragging && moved > SLOP {
                self.drop(core, rows, cells.drop_at(pointer).0);
            } else if let Some(name) = press.name.filter(|_| press.on_selection && !press.selecting) {
                self.select_only(&name);
            }
            return;
        }
        if press.sweeping {
            let frame = Rect::from_two_pos(origin + press.at, pointer);
            let mut names = press.before.clone();
            for index in cells.inside(frame) {
                if !names.contains(&rows[index].name) {
                    names.push(rows[index].name.clone());
                }
            }
            self.selected = names;
            // The keyboard goes on where the mouse was.
            let last = rows.get(cells.nearest(pointer).min(rows.len() - 1)).map(|row| row.name.clone());
            self.anchor.clone_from(&last);
            self.current = last;
            self.sort_selection();
            self.scroll_at_edge(ui, pointer, scroll, cells, rows.len());
            return;
        }
        if press.dragging {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let name = press.name.clone().unwrap_or_default();
            let more = if self.selected.contains(&name) { self.selected.len().max(1) - 1 } else { 0 };
            let label = if more > 0 { format!("{name}  +{more} more") } else { name.clone() };
            let user_id = rows.iter().find(|row| row.name == name).map(|row| row.user_id.clone());
            drag_note(ui, &label, Font::semibold(12.0), |painter, slot| {
                paint_avatar(core, painter, slot, user_id.as_deref().unwrap_or(""));
            });
            self.scroll_at_edge(ui, pointer, scroll, cells, rows.len());
            ui.ctx().request_repaint();
        }
    }

    fn scroll_at_edge(
        &mut self,
        ui: &Ui,
        pointer: Pos2,
        scroll: &Scroll,
        cells: &Cells,
        rows: usize,
    ) {
        const EDGE: f32 = 12.0;
        if pointer.y < scroll.view.min.y + EDGE {
            self.reveal = Some(cells.nearest(scroll.view.min).saturating_sub(cells.columns));
        } else if pointer.y > scroll.view.max.y - EDGE {
            self.reveal = Some((cells.nearest(scroll.view.left_bottom()) + cells.columns).min(rows - 1));
        } else {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }

    /// The line that shows where moved accounts go.
    fn drop_mark(&self, ui: &Ui, cells: &Cells) {
        let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else { return };
        if !self.press.as_ref().is_some_and(|press| press.dragging) {
            return;
        }
        ui.painter().rect_filled(cells.drop_at(pointer).1, 0.0, style().accent);
    }

    /// The frame that selects.
    fn frame_mark(&self, ui: &Ui, scroll: &Scroll) {
        let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else { return };
        if let Some(press) = self.press.as_ref().filter(|press| press.sweeping) {
            let color = style().accent;
            let frame = Rect::from_two_pos(scroll.origin() + press.at, pointer);
            let line = egui::Stroke::new(1.0, color);
            ui.painter().rect(frame, 0.0, color.gamma_multiply(0.15), line, egui::StrokeKind::Inside);
        }
    }

    /// What can be done with several accounts, at the bottom of the list.
    fn send_bar(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let corner = if s.modern { rect.height() / 2.0 } else { 0.0 };
        ui.painter().rect(rect, corner, s.solid_panel, egui::Stroke::new(1.0, s.accent), egui::StrokeKind::Inside);
        // Clicks between the buttons do not reach the list.
        ui.interact(rect, ui.scope_id().with("send bar"), Sense::click());
        let (font, padding, gap) = if s.modern { (Font::regular(12.0), 11.0, 6.0) } else { (SMALL, 7.0, 4.0) };
        let inner = rect.shrink2(vec2(if s.modern { 16.0 } else { 9.0 }, 5.0));
        let label = format!("{} selected", self.selected.len());
        let bold = Font::semibold(font.size);
        let label = text::label(ui.painter(), inner, Align2::LEFT_CENTER, &label, bold, s.text);
        let mut left = label.max.x + if s.modern { 14.0 } else { 7.0 };
        for (index, target) in Together::ALL.into_iter().enumerate() {
            let button = button(target.name()).font(font).padding(padding).tip(target.hint());
            let button = if index == 0 && s.modern { button.look(Look::Accent) } else { button };
            let width = button.width(ui.painter());
            if button.show(ui, area(left, inner.min.y, width, inner.height())).clicked() {
                core.act(move |app| app.ask_where_to_send(target));
            }
            left += width + gap;
        }
        // The classic list has no room for it, it is in the menu of the accounts as well.
        if s.modern {
            let hint = "Make them connections (friends) of one of them";
            let button = button("Connect").font(font).padding(padding).tip(hint);
            let width = button.width(ui.painter());
            if button.show(ui, area(left, inner.min.y, width, inner.height())).clicked() {
                core.act(App::ask_to_connect);
            }
        }
        let place = area(inner.max.x - inner.height() + 6.0, inner.min.y, inner.height(), inner.height());
        let clear = button("").id("clear selection").icon(Icon::Close).look(Look::Flat).tip("Clear the selection");
        if clear.show(ui, place).clicked() {
            self.selected.truncate(1);
            self.current = self.selected.first().cloned();
            self.anchor.clone_from(&self.current);
            self.ticking = false;
        }
    }

    fn drop(&mut self, core: &mut Core, rows: &[Row], target: usize) {
        let names = if self.selected.is_empty() { return } else { self.selected.clone() };
        let before = rows.get(target).map(|row| row.name.clone());
        let visible: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
        core.act(move |app| app.move_accounts(names, before, visible));
    }

    fn account_menu(&mut self, core: &mut Core, at: Pos2, name: &str) {
        let several = self.selected.len() > 1;
        let targets = if several { self.selected.clone() } else { vec![name.to_owned()] };
        let hidden = crate::features::headless::auto_hide(&core.settings);
        let all_hidden = targets.iter().all(|name| hidden.contains(name));

        let mut menu: Menu<Action> = Menu::default();
        let mode = JoinMode::load(&core.settings);
        menu.add(mode.name(), Box::new(move |app: &mut App| app.join_with(mode)));
        if several {
            let mut send: Menu<Action> = Menu::default();
            for target in Together::ALL {
                let action: Action = Box::new(move |app| app.ask_where_to_send(target));
                send.add(target.name(), action).tip(target.hint());
            }
            menu.sub("Send Together", send);
            let hint = "The others become connections (friends) of one of them";
            menu.add("Connect Accounts", Box::new(App::ask_to_connect)).tip(hint);
        }
        menu.add("Edit Note", Box::new(App::ask_for_note));
        let names = targets.clone();
        let check: Action = Box::new(move |app| app.check_cookies(names));
        menu.add(if several { "Check Cookies" } else { "Check Cookie" }, check);
        let names = targets.clone();
        let hide: Action = Box::new(move |app| app.set_auto_hide(&names, !all_hidden));
        menu.add("Auto Hide Window", hide).checked(all_hidden);
        let low = limits::low_accounts(&core.settings);
        let all_low = targets.iter().all(|name| low.contains(name));
        let names = targets.clone();
        let change: Action = Box::new(move |app| app.set_low_performance(&names, !all_low));
        let hint = "Start with fewer frames per second and lower graphics, see Settings > Roblox";
        menu.add("Low Performance", change).checked(all_low).tip(hint);
        menu.line();

        let mut copy: Menu<Action> = Menu::default();
        for (label, what) in [
            ("Copy Username", Copied::Username),
            ("Copy Password", Copied::Password),
            ("Copy User:Pass", Copied::Both),
            ("Copy Cookie", Copied::Cookie),
        ] {
            let names = targets.clone();
            let action: Action = Box::new(move |app| app.copy_accounts(&names, what));
            let allowed = what != Copied::Cookie || core.settings.flag("enable_copy_cookie", false);
            copy.add(label, action).enabled(allowed);
        }
        menu.sub("Copy Contents", copy);
        let names = targets.clone();
        menu.add("Save to Bitwarden", Box::new(move |app: &mut App| app.save_to_bitwarden(&names)));
        menu.line();

        let mut groups: Menu<Action> = Menu::default();
        for group in &self.group_names {
            let (names, target) = (targets.clone(), group.clone());
            groups.add(group.clone(), Box::new(move |app: &mut App| app.assign_group(&names, Some(&target)))).name();
        }
        groups.line();
        let names = targets.clone();
        groups.add("Remove from Group", Box::new(move |app: &mut App| app.assign_group(&names, None)));
        menu.sub("Move to Group", groups);
        menu.line();
        menu.add("Remove Account", Box::new(App::ask_to_remove_accounts));
        core.open_menu(at, menu);
    }

    fn right(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        ui.painter().rect_filled(rect, 0.0, s.panel);
        let left = rect.min.x + 10.0;
        let width = rect.width() - 20.0;
        // Small windows have a little less room than the controls want.
        let missing = (501.0 - rect.height()).clamp(0.0, 13.0);
        let at = |y: f32, height: f32| area(left, rect.min.y + y, width, height);
        let muted = |ui: &Ui, rect: Rect, label: &str| {
            text::label(ui.painter(), rect, Align2::LEFT_CENTER, label, SMALL, s.muted);
        };
        text::label(ui.painter(), at(10.0, 17.0), Align2::LEFT_CENTER, "Actions", Font::bold(13.0), s.text);
        let mode = JoinMode::load(&core.settings);
        let small = |y: f32| area(left + width - 18.0, rect.min.y + y, 18.0, 26.0);
        if mode == JoinMode::User {
            muted(ui, at(58.0, 26.0), "Username");
            friends_button(core, ui, small(62.0).min + vec2(2.0, 6.0));
            let place = at(92.0, 34.0);
            let field = Field::new("user", &mut self.user).placeholder("e.g. Builderman").indent(14.0).reserve(20.0);
            field.show(ui, place);
            if combo_field(ui, "users", place) {
                core.open_menu(place.left_bottom(), Self::users_menu(core));
            }
            muted(ui, at(134.0, 15.0), "Joins the game this user is in");
        } else {
            muted(ui, at(35.0, 15.0), &self.current_game(core));
            muted(ui, at(58.0, 26.0), "Place ID");
            self.game_fields(core, ui, rect);
        }

        let join = SplitButton { text: mode.label(core), icon: Icon::Enter, primary: true, tip: "" };
        let pressed = join.show(ui, at(199.0, 36.0));
        if pressed.clicked {
            core.act(move |app| app.join_with(mode));
        }
        if let Some(at) = pressed.menu {
            core.open_menu(at, Self::join_menu(core));
        }

        muted(ui, at(243.0, 26.0), "Recent games");
        if let Some(link) = DISCORD {
            let logo = ui.interact(small(247.0), ui.scope_id().with("discord"), Sense::click());
            pictures::paint(
                ui.painter(),
                area(small(247.0).min.x + 1.0, small(247.0).min.y + 5.0, 16.0, 16.0),
                "discord",
                pictures::Shape::Square,
                pictures::discord_logo,
            );
            tip(ui, &logo, "Join Discord server");
            if logo.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if logo.clicked() {
                core.open_link(link);
            }
        }
        self.recent_games(core, ui, at(277.0, 90.0 - (missing - 8.0).max(0.0)));

        let center = |label, icon| button(label).icon(icon);
        if center("Edit Note", Icon::Pencil).show(ui, at(375.0 - missing, 32.0)).clicked() {
            core.act(App::ask_for_note);
        }
        if center("Refresh List", Icon::Refresh).show(ui, at(415.0 - missing, 32.0)).clicked() {
            self.rows_key = None;
            core.act(App::refresh_accounts);
        }
        let home = SplitButton { text: "Launch Roblox Home", icon: Icon::Home, primary: false, tip: "" };
        let pressed = home.show(ui, at(455.0 - missing, 36.0));
        if pressed.clicked {
            core.act(App::launch_home);
        }
        if let Some(at) = pressed.menu {
            let mut menu: Menu<Action> = Menu::default();
            menu.add("Launch Browser Home", Box::new(App::launch_browser_home));
            core.open_menu(at, menu);
        }
    }

    /// The boxes for a game and a private server.
    fn game_fields(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (left, width) = (rect.min.x + 10.0, rect.width() - 20.0);
        let at = |y: f32, height: f32| area(left, rect.min.y + y, width, height);
        let small = |y: f32| area(left + width - 18.0, rect.min.y + y, 18.0, 26.0);
        let search = ui.interact(small(62.0), ui.scope_id().with("games"), Sense::click());
        let color = if search.hovered() { s.text } else { s.muted };
        Icon::Search.paint(ui.painter(), small(62.0).min + vec2(2.0, 6.0), 14.0, color);
        tip(ui, &search, "Games Selector");
        if search.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if search.clicked() {
            core.act(App::open_games_selector);
        }
        let heart = small(62.0).min + vec2(-20.0, 6.0);
        if self.heart(core, ui, heart) {
            core.open_menu(heart + vec2(-6.0, 22.0), self.favorites_menu(core));
        }

        let field = Field::new("place", &mut self.place_id).placeholder("e.g. 10449761463").indent(14.0);
        field.show(ui, at(92.0, 34.0));
        let hint = "Private Server Link (Optional)";
        text::label(ui.painter(), at(134.0, 15.0), Align2::LEFT_CENTER, hint, SMALL, s.muted);
        let field = Field::new("server", &mut self.private_server)
            .placeholder("VIP Link or Link Code")
            .indent(14.0)
            .reserve(20.0);
        field.show(ui, at(157.0, 34.0));
        if combo_field(ui, "server", at(157.0, 34.0)) {
            let below = at(157.0, 34.0).left_bottom();
            let mut menu: Menu<Action> = Menu::default();
            menu.add("Private Server Manager", Box::new(App::open_private_servers));
            core.open_menu(below, menu);
        }
        self.watch_inputs(core);
    }

    /// Looks up the name of the game after the inputs were changed.
    fn watch_inputs(&mut self, core: &mut Core) {
        let inputs = (self.place_id.clone(), self.private_server.clone());
        if self.game_of.as_ref() == Some(&inputs) {
            return;
        }
        self.game_of = Some(inputs);
        self.game_name.clear();
        core.restart_timer("game name", Duration::from_millis(350), App::look_up_game);
    }

    /// Shows a name, unless the inputs changed since it was requested.
    pub fn set_game_name(&mut self, inputs: &(String, String), name: Option<&str>) {
        if self.game_of.as_ref() != Some(inputs) {
            return;
        }
        self.game_name = name.map(current).unwrap_or_default();
    }

    /// The name of the game in the boxes. The one of the user counts more than the one on Roblox.
    fn current_game(&self, core: &Core) -> String {
        match core.favorites.find(&self.place_id, &self.private_server) {
            Some(game) if !game.custom_name.is_empty() => current(&game.custom_name),
            _ => self.game_name.clone(),
        }
    }

    /// The icon that opens the favorites. It has a color when the game in the boxes is one. Returns whether it was
    /// clicked.
    fn heart(&self, core: &Core, ui: &Ui, corner: Pos2) -> bool {
        let place = Rect::from_min_size(corner, vec2(14.0, 14.0));
        let response = ui.interact(place.expand(4.0), ui.scope_id().with("favorites"), Sense::click());
        let s = style();
        let is_favorite = core.favorites.find(&self.place_id, &self.private_server).is_some();
        let color = if is_favorite { s.accent_text } else { s.muted };
        Icon::Heart.paint(ui.painter(), place.min, 14.0, if response.hovered() { s.text } else { color });
        tip(ui, &response, "Favorites");
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        response.clicked()
    }

    /// Fills in a favorite, or makes one of the game in the boxes.
    fn favorites_menu(&self, core: &Core) -> Menu<Action> {
        let mut menu: Menu<Action> = Menu::default();
        let favorites = core.favorites.list();
        for game in favorites.iter().take(MOST_FAVORITES) {
            let picked = game.clone();
            let pick = move |app: &mut App| app.pages.accounts.set_game(&picked.place_id, &picked.private_server);
            menu.add(game.label(), Box::new(pick)).name();
        }
        if favorites.is_empty() {
            menu.add("No favorite games", Box::new(|_: &mut App| {})).enabled(false);
        }
        menu.line();
        if let Some(game) = core.favorites.find(&self.place_id, &self.private_server) {
            let renamed = game.clone();
            menu.add("Rename This Game", Box::new(move |app: &mut App| app.ask_to_rename_favorite(renamed)));
            menu.add("Remove This Game", Box::new(move |app: &mut App| app.remove_favorite(&game)));
        } else {
            let is_empty = self.place_id.trim().is_empty() && self.private_server.trim().is_empty();
            menu.add("Save This Game", Box::new(App::ask_to_save_game)).enabled(!is_empty);
        }
        menu.add("All Favorites", Box::new(App::open_favorites));
        menu
    }

    pub fn set_game(&mut self, place_id: &str, private_server: &str) {
        self.place_id = place_id.to_owned();
        self.private_server = private_server.to_owned();
    }

    fn update_recent(&mut self, core: &Core) {
        let limit = core.settings.integer("max_recent_games", 10, 5..=50);
        let key = (core.recent.version(), core.favorites.version(), limit);
        if self.recent_key != Some(key) {
            self.recent_key = Some(key);
            self.recent = core.recent.list(limit as usize);
            for game in &mut self.recent {
                if let Some(favorite) = core.favorites.find(&game.place_id, &game.private_server) {
                    game.custom_name = favorite.custom_name;
                }
            }
            self.recent_selected = None;
        }
    }

    fn recent_games(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        self.update_recent(core);
        let inner = list_frame(ui, rect);
        let s = style();
        let games = std::mem::take(&mut self.recent);
        let rows = crate::ui::widgets::Rows { height: 22.0, count: games.len(), reveal: None };
        rows.show(ui, "recent", inner, |ui, index, row| {
            let game = &games[index];
            let response = ui.interact(row, ui.scope_id().with(index), Sense::click());
            if response.is_pointer_button_down_on() || response.secondary_clicked() {
                self.recent_selected = Some(index);
            }
            if self.recent_selected == Some(index) {
                ui.painter().rect_filled(row, 0.0, s.select);
            }
            let label = game.label();
            let line = Rect::from_min_max(pos2(row.min.x + 9.0, row.min.y), pos2(row.max.x - 3.0, row.max.y));
            let elide = text::Elide::Right;
            text::verbatim(|| text::elided(ui.painter(), line, Align2::LEFT_CENTER, &label, SMALL, s.text, elide));
            if response.double_clicked() {
                self.place_id.clone_from(&game.place_id);
                self.private_server.clone_from(&game.private_server);
                if JoinMode::load(&core.settings) == JoinMode::User {
                    core.save_setting(JoinMode::SETTING, JoinMode::Place.key());
                }
            }
            if response.secondary_clicked()
                && let Some(at) = response.interact_pointer_pos()
            {
                let game = game.clone();
                let mut menu: Menu<Action> = Menu::default();
                menu.add("Delete", Box::new(move |app: &mut App| app.delete_recent_game(&game)));
                core.open_menu(at, menu);
            }
        });
        self.recent = games;
    }
}

/// Says which game is in the boxes.
fn current(name: &str) -> String {
    if name.chars().count() > 28 {
        format!("Current: {}..", name.chars().take(26).collect::<String>())
    } else {
        format!("Current: {name}")
    }
}

/// What the button that joins does. The user picks it in the menu of the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinMode {
    Place,
    User,
    JobId,
    SmallServer,
    NearestServer,
}

impl JoinMode {
    pub const ALL: [Self; 5] = [Self::Place, Self::User, Self::JobId, Self::SmallServer, Self::NearestServer];
    pub const SETTING: &str = "join_button";

    pub fn load(settings: &Settings) -> Self {
        let saved = settings.text(Self::SETTING);
        Self::ALL.into_iter().find(|mode| mode.key() == saved).unwrap_or(Self::Place)
    }

    /// How it is saved.
    pub fn key(self) -> &'static str {
        match self {
            Self::Place => "place",
            Self::User => "user",
            Self::JobId => "job_id",
            Self::SmallServer => "small_server",
            Self::NearestServer => "nearest_server",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Place => "Join Place ID",
            Self::User => "Join User",
            Self::JobId => "Join Job ID",
            Self::SmallServer => "Join Small Server",
            Self::NearestServer => "Join Lowest Ping",
        }
    }

    /// The text of the button, which also tells that something takes a while.
    fn label(self, core: &Core) -> &'static str {
        if self == Self::NearestServer && core.launcher.is_searching() { "Measuring..." } else { self.name() }
    }
}

/// What to copy from accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Username,
    Password,
    Both,
    Cookie,
}

impl Copied {
    pub fn name(self) -> &'static str {
        match self {
            Self::Username => "username",
            Self::Password => "password",
            Self::Both => "user_pass",
            Self::Cookie => "cookie",
        }
    }
}

/// The icon that opens the friends of the account.
fn friends_button(core: &mut Core, ui: &Ui, corner: Pos2) {
    let place = Rect::from_min_size(corner, vec2(14.0, 14.0));
    let response = ui.interact(place.expand(4.0), ui.scope_id().with("friends"), Sense::click());
    let s = style();
    Icon::Friends.paint(ui.painter(), place.min, 14.0, if response.hovered() { s.text } else { s.muted });
    tip(ui, &response, "Friends");
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() {
        core.act(App::open_friends);
    }
}

/// Where the bar for several accounts is.
fn bar_place(list: Rect) -> Rect {
    if style().modern {
        let width = list.width().min(520.0);
        area((list.center().x - width / 2.0).round(), list.max.y - 46.0, width, 42.0)
    } else {
        Rect::from_min_max(pos2(list.min.x + 4.0, list.max.y - 38.0), list.max - vec2(4.0, 4.0))
    }
}

/// Where several accounts are sent together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Together {
    Server,
    Game,
    User,
    PrivateServer,
}

impl Together {
    pub const ALL: [Self; 4] = [Self::Server, Self::Game, Self::User, Self::PrivateServer];

    pub fn name(self) -> &'static str {
        match self {
            Self::Server => "Same Server",
            Self::Game => "Game",
            Self::User => "User",
            Self::PrivateServer => "VIP Server",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Server => "All of them join one public server with room for everybody, who ends up elsewhere is sent again",
            Self::Game => "All of them join a game, Roblox chooses the servers",
            Self::User => "All of them join the server a user plays in",
            Self::PrivateServer => "All of them join a private server",
        }
    }
}

fn paint_row(core: &Core, ui: &Ui, rect: Rect, row: &Row, selected: bool, several: bool, usage: Option<&Usage>) {
    let rect = if several {
        if selected {
            ui.painter().rect_filled(rect.with_max_x(rect.min.x + TICK_ROOM), 0.0, style().select);
        }
        tick(ui.painter(), pos2(rect.min.x + 17.0, rect.center().y), selected);
        rect.with_min_x(rect.min.x + TICK_ROOM)
    } else {
        rect
    };
    let line = AccountRow::new(core, ui, rect, &row.user_id, selected, row.flagged);
    let s = &line.style;
    if usage.is_some() {
        line.dot(line.avatar.min + vec2(15.0, 15.0), s.success);
    }
    let name = line.name(&row.name);
    if let Some((icon, hint)) = row.badge(core) {
        let badge = line.reserve(16.0, 6.0);
        let badge = area(badge.min.x, badge.min.y + 6.0, 16.0, 16.0);
        icon.paint(line.painter(), badge.min + vec2(1.0, 1.0), 14.0, Color32::WHITE);
        let response = ui.interact(badge, ui.scope_id().with(("plus", &row.name)), Sense::hover());
        tip(ui, &response, hint);
    }
    line.note(&row.note);
    if let Some(usage) = usage {
        let small = Font::regular(10.0);
        line.line(4.0);
        line.put(&format!("{:.0} MB", usage.ram_mb), small, s.accent_text, 4.0);
        line.line(4.0);
        line.put(&format!("{:.1}%", usage.cpu_percent), small, s.success, 4.0);
    }
    line.explain(ui, name, &row.name, &core.cookie_status(&row.name, row.flagged));
}
