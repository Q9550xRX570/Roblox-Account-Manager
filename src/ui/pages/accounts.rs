//! The account list and everything that can be started from it.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use egui::{Align2, Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::accounts::encryption::Method;
use crate::accounts::list;
use crate::features::games::Game;
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::{Font, Weight};
use crate::ui::icons::Icon;
use crate::ui::main_window::drag_note;
use crate::ui::pictures;
use crate::ui::style::{Style, style};
use crate::ui::text;
use crate::ui::widgets::{
    Field, Look, Menu, Scroll, SplitButton, area, button, clipped, combo_field, list_frame, pointer_over, tip,
};

const RIGHT_PANEL: f32 = 228.0;
const ROW: f32 = 28.0;
const AVATAR: f32 = 22.0;
const SMALL: Font = Font::regular(11.0);

/// What a row of the list shows.
#[derive(Clone, Debug)]
struct Row {
    name: String,
    note: String,
    user_id: String,
    plus: bool,
    flagged: bool,
}

/// Memory and processor time of an account's game.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub ram_mb: Option<f64>,
    pub cpu_percent: Option<f64>,
}

struct Press {
    name: String,
    at: Pos2,
    since: f64,
    /// The press landed on something that was selected already.
    on_selection: bool,
    /// Ctrl or Shift was held.
    selecting: bool,
    dragging: bool,
    /// The selection follows the mouse.
    sweeping: bool,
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

    pub place_id: String,
    pub private_server: String,
    /// The inputs whose game is shown in `game_name`.
    game_of: Option<(String, String)>,
    game_name: String,

    recent: Vec<Game>,
    recent_key: Option<(u64, i64)>,
    recent_selected: Option<usize>,

    /// Accounts that play right now.
    pub activity: HashMap<String, Activity>,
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
            place_id: core.settings.text("last_place_id"),
            private_server: core.settings.text("last_private_server"),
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
                plus: account.roblox_plus == Some(true),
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
        if response.has_focus() && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.search.clear();
        }

        self.group_tabs(core, ui, area(left, top + 77.0, width, 30.0));
        let bottom = rect.max.y - 10.0 - 36.0;
        let list = Rect::from_min_max(pos2(left, top + 115.0), pos2(left + width, bottom - 8.0));
        self.list(core, ui, list);

        let add = SplitButton { text: "Add Account", icon: Icon::Plus, primary: false, tip: "" };
        let pressed = add.show(ui, area(left, bottom, width - 92.0, 36.0));
        if pressed.clicked {
            core.act(|app| app.add_account(String::new()));
        }
        if let Some(at) = pressed.menu {
            let mut menu: Menu<Action> = Menu::default();
            menu.add("Import Cookie", Box::new(App::ask_for_cookies));
            menu.add("Import User:Pass", Box::new(App::ask_for_passwords));
            menu.add("Account Creator", Box::new(App::open_account_creator));
            menu.add("Javascript", Box::new(App::ask_for_javascript));
            core.open_menu(at, menu);
        }
        let remove = button("Remove").icon(Icon::Trash).font(Font::regular(12.0));
        if remove.show(ui, area(left + width - 86.0, bottom, 86.0, 36.0)).clicked() {
            core.act(App::ask_to_remove_accounts);
        }
    }

    fn group_tabs(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let mut tabs: Vec<(Option<&str>, f32)> = Vec::new();
        let font = Font::regular(10.0);
        let names = std::iter::once(None).chain(self.group_names.iter().map(|name| Some(name.as_str())));
        for name in names {
            tabs.push((name, button(name.unwrap_or("All")).font(font).width(ui.painter())));
        }
        let length = tabs.iter().map(|(_, width)| width + 4.0).sum::<f32>() + 24.0;
        let limit = (length - rect.width()).max(0.0);
        let slot = ui.scope_id().with("group scroll");
        let mut offset = ui.data(|data| data.get_temp::<f32>(slot)).unwrap_or(0.0).clamp(0.0, limit);
        if pointer_over(ui, rect) {
            offset -= ui.input(|input| {
                let wheel = input.events.iter().filter_map(|event| match event {
                    egui::Event::MouseWheel { delta, .. } => Some((delta.x + delta.y) * 40.0),
                    _ => None,
                });
                wheel.sum::<f32>()
            });
            offset = offset.clamp(0.0, limit);
        }
        // The bar takes the lower part, without it the tabs are centered.
        let top = if limit > 0.0 { rect.min.y } else { rect.min.y + 4.0 };
        let mut picked = None;
        let mut menu_for = None;
        let view = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 30.0));
        clipped(ui, "groups", view, |ui| {
            let mut x = rect.min.x - offset.round();
            for (name, width) in &tabs {
                let tab = button(name.unwrap_or("All"))
                    .id(("group", name))
                    .look(Look::GroupTab(self.group.as_deref() == *name))
                    .font(font);
                let response = tab.show(ui, area(x, top, *width, 22.0));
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
            if add.show(ui, area(x, top, 24.0, 22.0)).clicked() {
                core.act(App::ask_for_new_group);
            }
        });
        if limit > 0.0 {
            let size = rect.width() * rect.width() / length;
            let room = rect.width() - size;
            let bar = area(rect.min.x + room * offset / limit, rect.min.y + 24.0, size, 3.0);
            let response = ui.interact(bar.expand2(vec2(0.0, 4.0)), slot.with("bar"), Sense::drag());
            offset = (offset + response.drag_delta().x / room.max(1.0) * limit).clamp(0.0, limit);
            let color = if response.hovered() || response.dragged() { 0xB4 } else { 0x97 };
            ui.painter().rect_filled(bar, 1.5, Color32::from_gray(color));
        }
        ui.data_mut(|data| data.insert_temp(slot, offset));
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

    fn list(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let inner = list_frame(ui, rect);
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
        let mut scroll = Scroll::vertical(ui, "accounts", inner, rows.len() as f32 * ROW);
        if let Some(row) = self.reveal.take() {
            scroll.reveal(row as f32 * ROW, ROW);
        }
        let origin = scroll.origin();
        let row_at = |y: f32| (((y - origin.y) / ROW).floor().max(0.0) as usize).min(rows.len());
        self.keys(core, ui, id);
        self.mouse(core, ui, &rows, &scroll, &row_at, id);
        if response.secondary_clicked()
            && let Some(at) = response.interact_pointer_pos()
            && let Some(row) = rows.get(row_at(at.y))
            && scroll.view.contains(at)
        {
            ui.memory_mut(|memory| memory.request_focus(id));
            if !self.selected.contains(&row.name) {
                self.select_only(&row.name);
            }
            self.account_menu(core, at, &row.name);
        }

        let activity = core.settings.flag("presence_indicator", false);
        clipped(ui, "accounts", scroll.view, |ui| {
            let first = row_at(scroll.view.min.y);
            for (index, row) in rows.iter().enumerate().skip(first) {
                let place = area(origin.x, origin.y + index as f32 * ROW, scroll.view.width(), ROW);
                if place.min.y > scroll.view.max.y {
                    break;
                }
                let selected = self.selected.contains(&row.name);
                let usage = activity.then(|| self.activity.get(&row.name)).flatten();
                paint_row(core, ui, place, row, selected, usage, &s);
            }
            self.drop_mark(ui, &scroll, rows.len());
        });
        scroll.finish(ui);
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

    fn keys(&mut self, core: &Core, ui: &Ui, id: egui::Id) {
        if !ui.memory(|memory| memory.has_focus(id)) || core.menu_is_open() {
            return;
        }
        let several = core.settings.flag("enable_multi_select", false);
        ui.memory_mut(|memory| {
            let filter = egui::EventFilter { vertical_arrows: true, ..Default::default() };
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
            let target = if pressed(Key::ArrowDown) {
                Some(current + 1)
            } else if pressed(Key::ArrowUp) {
                Some(current.saturating_sub(1))
            } else if pressed(Key::PageDown) {
                Some(current + 10)
            } else if pressed(Key::PageUp) {
                Some(current.saturating_sub(10))
            } else if pressed(Key::Home) {
                Some(0)
            } else if pressed(Key::End) {
                Some(last)
            } else {
                None
            };
            (target, input.modifiers.shift, input.modifiers.command && pressed(Key::A))
        });
        if all && several {
            self.selected = self.rows.iter().map(|row| row.name.clone()).collect();
        }
        if let Some(target) = target {
            let target = target.min(last);
            let name = self.rows[target].name.clone();
            if shift && several {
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
        row_at: &impl Fn(f32) -> usize,
        id: egui::Id,
    ) {
        const HOLD: f64 = 0.2;
        const SLOP: f32 = 8.0;
        let several = core.settings.flag("enable_multi_select", false);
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
        if pressed && pointer_over(ui, scroll.view) && !core.menu_is_open() {
            ui.memory_mut(|memory| memory.request_focus(id));
            let Some(row) = rows.get(row_at(pointer.y)) else {
                if several && !modifiers.command && !modifiers.shift {
                    self.selected.clear();
                }
                return;
            };
            let on_selection = self.selected.contains(&row.name);
            let selecting = several && (modifiers.command || modifiers.shift);
            if several && modifiers.command {
                self.toggle(&row.name);
            } else if several && modifiers.shift {
                self.select_range(&row.name);
            } else if !on_selection {
                self.select_only(&row.name);
            } else {
                self.current = Some(row.name.clone());
            }
            self.press = Some(Press {
                name: row.name.clone(),
                at: pointer,
                since: now,
                on_selection,
                selecting,
                dragging: false,
                sweeping: false,
            });
            return;
        }
        let Some(press) = &mut self.press else { return };
        let moved = (pointer.x - press.at.x).abs() + (pointer.y - press.at.y).abs();
        if down && !press.dragging && !press.sweeping && !press.selecting {
            if moved > SLOP {
                press.dragging = press.on_selection;
                press.sweeping = !press.on_selection;
            } else if now - press.since >= HOLD {
                press.dragging = true;
            } else {
                ui.ctx().request_repaint_after_secs((HOLD - (now - press.since)) as f32);
            }
        }
        if !down {
            let Some(press) = self.press.take() else { return };
            if press.dragging && moved > SLOP {
                self.drop(core, rows, insert_position(rows.len(), pointer.y - scroll.origin().y));
            } else if press.on_selection && !press.selecting {
                self.select_only(&press.name);
            }
            return;
        }
        if press.sweeping {
            let name = rows[row_at(pointer.y).min(rows.len() - 1)].name.clone();
            if several {
                self.select_range(&name);
            } else {
                self.select_only(&name);
            }
            self.scroll_at_edge(ui, pointer, scroll, row_at, rows.len());
            return;
        }
        if press.dragging {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let name = press.name.clone();
            let more = if self.selected.contains(&name) { self.selected.len().max(1) - 1 } else { 0 };
            let label = if more > 0 { format!("{name}  +{more} more") } else { name.clone() };
            let user_id = rows.iter().find(|row| row.name == name).map(|row| row.user_id.clone());
            drag_note(ui, &label, Font::semibold(12.0), |painter, slot| {
                paint_avatar(core, painter, slot, user_id.as_deref().unwrap_or(""));
            });
            self.scroll_at_edge(ui, pointer, scroll, row_at, rows.len());
            ui.ctx().request_repaint();
        }
    }

    fn scroll_at_edge(
        &mut self,
        ui: &Ui,
        pointer: Pos2,
        scroll: &Scroll,
        row_at: &impl Fn(f32) -> usize,
        rows: usize,
    ) {
        const EDGE: f32 = 12.0;
        if pointer.y < scroll.view.min.y + EDGE {
            self.reveal = Some(row_at(scroll.view.min.y).saturating_sub(1));
        } else if pointer.y > scroll.view.max.y - EDGE {
            self.reveal = Some((row_at(scroll.view.max.y) + 1).min(rows - 1));
        } else {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }

    /// The line that shows where moved accounts go.
    fn drop_mark(&self, ui: &Ui, scroll: &Scroll, rows: usize) {
        let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else { return };
        if !self.press.as_ref().is_some_and(|press| press.dragging) {
            return;
        }
        let target = insert_position(rows, pointer.y - scroll.origin().y);
        let mut y = scroll.origin().y + target as f32 * ROW - 1.0;
        if target == rows {
            y -= 1.0;
        }
        ui.painter().rect_filled(area(scroll.view.min.x, y, scroll.view.width(), 2.0), 0.0, style().accent);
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
        menu.add("Join Place ID", Box::new(App::join_place));
        menu.add("Edit Note", Box::new(App::ask_for_note));
        let names = targets.clone();
        let check: Action = Box::new(move |app| app.check_cookies(names));
        menu.add(if several { "Check Cookies" } else { "Check Cookie" }, check);
        let names = targets.clone();
        let hide: Action = Box::new(move |app| app.set_auto_hide(&names, !all_hidden));
        menu.add("Auto Hide Window", hide).checked(all_hidden);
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
        menu.line();

        let mut groups: Menu<Action> = Menu::default();
        for group in &self.group_names {
            let (names, target) = (targets.clone(), group.clone());
            groups.add(group.clone(), Box::new(move |app: &mut App| app.assign_group(&names, Some(&target))));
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
        muted(ui, at(35.0, 15.0), &self.game_name);
        muted(ui, at(58.0, 26.0), "Place ID");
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

        let field = Field::new("place", &mut self.place_id).placeholder("e.g. 10449761463").indent(14.0);
        field.show(ui, at(92.0, 34.0));
        muted(ui, at(134.0, 15.0), "Private Server Link (Optional)");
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

        let join = SplitButton { text: "Join Place ID", icon: Icon::Enter, primary: true, tip: "" };
        let pressed = join.show(ui, at(199.0, 36.0));
        if pressed.clicked {
            core.act(App::join_place);
        }
        if let Some(at) = pressed.menu {
            let mut menu: Menu<Action> = Menu::default();
            menu.add("Join User", Box::new(App::ask_for_user_to_join));
            menu.add("Job ID", Box::new(App::ask_for_job_id));
            menu.add("Small Server", Box::new(App::join_small_server));
            core.open_menu(at, menu);
        }

        muted(ui, at(243.0, 26.0), "Recent games");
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
            crate::platform::open_link("https://discord.gg/SZaZU8zwZA");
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
        self.game_name = match name {
            Some(name) if name.chars().count() > 28 => {
                format!("Current: {}..", name.chars().take(26).collect::<String>())
            }
            Some(name) => format!("Current: {name}"),
            None => String::new(),
        };
    }

    pub fn set_game(&mut self, place_id: &str, private_server: &str) {
        self.place_id = place_id.to_owned();
        self.private_server = private_server.to_owned();
    }

    fn recent_games(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let limit = core.settings.integer("max_recent_games", 10, 5..=50);
        let key = (core.recent.version(), limit);
        if self.recent_key != Some(key) {
            self.recent_key = Some(key);
            self.recent = core.recent.list(limit as usize);
            self.recent_selected = None;
        }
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
            let name = if game.name.is_empty() { &game.place_id } else { &game.name };
            let label = if game.private_server.is_empty() { name.clone() } else { format!("[P] {name}") };
            let line = Rect::from_min_max(pos2(row.min.x + 9.0, row.min.y), pos2(row.max.x - 3.0, row.max.y));
            let elide = text::Elide::Right;
            text::elided(ui.painter(), line, Align2::LEFT_CENTER, &label, SMALL, s.text, elide);
            if response.double_clicked() {
                self.place_id.clone_from(&game.place_id);
                self.private_server.clone_from(&game.private_server);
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

fn insert_position(rows: usize, y: f32) -> usize {
    ((y / ROW).round().max(0.0) as usize).min(rows)
}

fn paint_avatar(core: &Core, painter: &egui::Painter, rect: Rect, user_id: &str) {
    let load = || pictures::decode(&core.avatars.read(user_id)?);
    let key = ("avatar", user_id, core.avatars.version(user_id));
    if user_id.is_empty() || !pictures::paint(painter, rect, key, pictures::Shape::Circle, load) {
        painter.circle_filled(rect.center(), rect.width() / 2.0, style().select);
    }
}

fn paint_row(
    core: &Core,
    ui: &mut Ui,
    rect: Rect,
    row: &Row,
    selected: bool,
    usage: Option<&Activity>,
    s: &Style,
) {
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 0.0, s.select);
    }
    let right = rect.max.x - 6.0;
    let painter = painter.with_clip_rect(
        painter.clip_rect().intersect(Rect::from_min_max(rect.min, pos2(rect.max.x, rect.max.y))),
    );
    // Accounts with a bad cookie are tinted, a little more behind their contents.
    let tint = |area: Rect| {
        if row.flagged {
            painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(200, 50, 50, 15));
        }
    };
    tint(Rect::from_min_max(pos2(rect.min.x + 6.0, rect.min.y), rect.max));
    let avatar = area(rect.min.x + 10.0, rect.min.y + 3.0, AVATAR, AVATAR);
    tint(avatar);
    tint(avatar);
    paint_avatar(core, &painter, avatar, &row.user_id);
    let dot = |corner: Pos2, color: Color32| {
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(avatar));
        painter.circle_filled(corner + vec2(4.0, 4.0), 4.0, s.solid_bg);
        painter.circle_filled(corner + vec2(4.0, 4.0), 3.0, color);
    };
    if usage.is_some() {
        dot(avatar.min + vec2(15.0, 15.0), s.success);
    }
    if row.flagged {
        dot(avatar.min, s.warning);
    }

    let x = std::cell::Cell::new(avatar.max.x + 6.0);
    let put = |label: &str, font: Font, color: Color32, gap: f32| {
        let left = x.get();
        let width = text::width(&painter, label, font).ceil();
        let end = (left + width).min(right).max(left);
        let place = Rect::from_min_max(pos2(left, rect.min.y), pos2(end, rect.max.y));
        tint(place);
        let clip = painter.with_clip_rect(painter.clip_rect().intersect(place.expand2(vec2(1.0, 0.0))));
        text::label(&clip, place, Align2::LEFT_CENTER, label, font, color);
        x.set(left + width + gap);
        place
    };
    let name = if row.flagged {
        put(&row.name, Font { weight: Weight::Italic, size: 11.0 }, s.warning, 6.0)
    } else {
        put(&row.name, SMALL, s.text, 6.0)
    };
    if row.plus {
        let badge = area(x.get(), rect.min.y + 6.0, 16.0, 16.0);
        Icon::RobloxPlus.paint(&painter, badge.min + vec2(1.0, 1.0), 14.0, Color32::WHITE);
        let response = ui.interact(badge, ui.scope_id().with(("plus", &row.name)), Sense::hover());
        tip(ui, &response, "Roblox Plus");
        x.set(badge.max.x + 6.0);
    }
    if !row.note.is_empty() {
        put("|", SMALL, s.muted, 6.0);
        put(&row.note, Font::semibold(11.0), s.note, 6.0);
    }
    if let Some(usage) = usage {
        let small = Font::regular(10.0);
        let ram = usage.ram_mb.map_or_else(|| "N/A".into(), |ram| format!("{ram:.0} MB"));
        let cpu = usage.cpu_percent.map_or_else(|| "N/A".into(), |cpu| format!("{cpu:.1}%"));
        put("|", SMALL, s.muted, 4.0);
        put(&ram, small, s.accent_text, 4.0);
        put("|", SMALL, s.muted, 4.0);
        put(&cpu, small, s.success, 4.0);
    }
    let lines = core.cookie_status(&row.name, row.flagged);
    let response = ui.interact(name, ui.scope_id().with(("name", &row.name)), Sense::hover());
    tip(ui, &response, &lines);
}
