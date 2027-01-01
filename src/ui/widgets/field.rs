//! Text and number fields.

use std::ops::RangeInclusive;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{Align2, AsIdSalt, Color32, IdSalt, Key, Rect, Response, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2};

use super::popup::{MenuResult, OpenMenu};
use super::scroll::{Scroll, clipped, pointer_over, wheel_ticks};
use super::{Menu, area, framed, inject, tip};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::style::style;
use crate::ui::text;

/// Default text size of the original, 10 points.
pub const FIELD_FONT: Font = Font::regular(40.0 / 3.0);

/// One line of text.
pub struct Field<'a> {
    text: &'a mut String,
    salt: IdSalt,
    placeholder: &'a str,
    font: Font,
    secret: bool,
    /// Whether a secret can be read, with an eye that changes it.
    eye: Option<&'a mut bool>,
    enabled: bool,
    read_only: bool,
    clear: bool,
    right: f32,
    tip: &'a str,
    limit: usize,
    focus: bool,
    select_all: bool,
    bare: bool,
    hollow: bool,
    indent: f32,
    icon: Option<Icon>,
}

impl<'a> Field<'a> {
    pub fn new(salt: impl AsIdSalt, text: &'a mut String) -> Self {
        Self {
            text,
            salt: Self::salt(salt),
            placeholder: "",
            font: FIELD_FONT,
            secret: false,
            eye: None,
            enabled: true,
            read_only: false,
            clear: false,
            right: 0.0,
            tip: "",
            limit: 32_767,
            focus: false,
            select_all: false,
            bare: false,
            hollow: false,
            indent: 9.0,
            icon: None,
        }
    }

    /// What the ID of a field is made of, also the one that has the keyboard.
    fn salt(salt: impl AsIdSalt) -> IdSalt {
        IdSalt::new(("field", salt))
    }

    pub fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = placeholder;
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    /// Shows dots instead of the text.
    pub fn secret(mut self, secret: bool) -> Self {
        self.secret = secret;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Shows a button that empties the field.
    /// Hides the text, with an eye at the right end that shows it.
    pub fn eye(mut self, shown: &'a mut bool) -> Self {
        self.secret = true;
        self.eye = Some(shown);
        self
    }

    pub fn clear_button(mut self) -> Self {
        self.clear = true;
        self
    }

    /// Keeps room for something at the right end.
    pub fn reserve(mut self, width: f32) -> Self {
        self.right = width;
        self
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    /// The longest text that can be typed.
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    /// Takes the keyboard when it is shown.
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn select_all(mut self, select_all: bool) -> Self {
        self.select_all = select_all;
        self
    }

    /// Room in front of the text.
    pub fn indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    /// Makes the ends round and shows an icon in front of the text.
    pub fn pill(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self.indent = 34.0;
        self
    }

    /// Without background and border.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Without background.
    pub fn hollow(mut self) -> Self {
        self.hollow = true;
        self
    }

    pub fn show(self, ui: &mut Ui, rect: Rect) -> Response {
        let s = style();
        let id = ui.scope_id().with(self.salt);
        menu_first(ui, id);
        let focused = ui.memory(|memory| memory.has_focus(id));
        if !self.bare {
            let fill = match (self.hollow, s.modern) {
                (false, _) => s.input,
                // It is on a card, which has the color of other fields.
                (true, true) => s.panel,
                (true, false) => Color32::TRANSPARENT,
            };
            let line = if focused { s.accent } else { s.line };
            if let Some(icon) = self.icon {
                let radius = rect.height() / 2.0;
                ui.painter().rect(rect, radius, fill, Stroke::new(1.0, line), StrokeKind::Inside);
                icon.paint(ui.painter(), pos2(rect.min.x + 12.0, rect.center().y - 7.0), 14.0, s.muted);
            } else {
                framed(ui.painter(), rect, fill, line);
            }
        }
        let clear = self.clear && self.enabled && !self.text.is_empty();
        let right = self.right + if clear || self.eye.is_some() { 22.0 } else { 0.0 };
        let hidden = self.secret && !self.eye.as_deref().is_some_and(|shown| *shown);
        if self.secret && !hidden && focused {
            // It would end in the clipboard history of Windows.
            ui.input_mut(|input| input.events.retain(|event| !matches!(event, egui::Event::Copy | egui::Event::Cut)));
        }
        let inner = Rect::from_min_max(
            pos2(rect.min.x + self.indent, rect.min.y + 1.0),
            pos2(rect.max.x - 9.0 - right, rect.max.y - 1.0),
        );
        let color = if self.enabled { s.text } else { s.muted };
        if self.text.is_empty() && !self.placeholder.is_empty() {
            let painter = ui.painter().with_clip_rect(inner.intersect(ui.clip_rect()));
            text::label(&painter, inner, Align2::LEFT_CENTER, self.placeholder, self.font, s.text.gamma_multiply(0.5));
        }
        let mut shown;
        let content: &mut String = if self.read_only {
            shown = self.text.clone();
            &mut shown
        } else {
            &mut *self.text
        };
        let view = View::new(ui, id, content, hidden, self.font, inner);
        let edit = TextEdit::singleline(content)
            .id(id)
            .font(self.font.id())
            .text_color(color)
            .password(hidden)
            .interactive(self.enabled)
            .char_limit(self.limit)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .align(Align2::LEFT_CENTER)
            .desired_width(view.rect.width())
            .min_size(view.rect.size());
        // The whole field takes clicks, not only the text. Only the text is a stop for the Tab key.
        let around = ui.interact(rect, id.with("around"), Sense::CLICK);
        let response = clipped(ui, self.salt, inner, |ui| ui.put(view.rect, edit));
        view.follow_cursor(ui, id, content, hidden, self.font, inner);
        if self.focus || around.clicked() {
            response.request_focus();
        }
        if self.select_all {
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let end = CCursor::new(self.text.chars().count());
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
            state.store(ui.ctx(), id);
        }
        if clear {
            let spot = area(rect.max.x - 25.0, rect.center().y - 8.0, 16.0, 16.0);
            let cross = ui.interact(spot, id.with("clear"), Sense::CLICK);
            let color = if cross.hovered() { s.text } else { s.muted };
            let (center, arm) = (spot.center(), 3.5);
            let stroke = egui::Stroke::new(1.2, color);
            ui.painter().line_segment([center - vec2(arm, arm), center + vec2(arm, arm)], stroke);
            ui.painter().line_segment([center + vec2(arm, -arm), center + vec2(-arm, arm)], stroke);
            if cross.clicked() {
                self.text.clear();
                response.request_focus();
            }
        }
        if let Some(shown) = self.eye {
            let spot = area(rect.max.x - 27.0, rect.center().y - 9.0, 18.0, 18.0);
            let eye = ui.interact(spot, id.with("eye"), Sense::CLICK);
            let icon = if *shown { Icon::EyeOff } else { Icon::Eye };
            icon.paint(ui.painter(), spot.min + vec2(1.0, 1.0), 16.0, if eye.hovered() { s.text } else { s.muted });
            tip(ui, &eye, if *shown { "Hide" } else { "Show" });
            if eye.clicked() {
                *shown = !*shown;
                response.request_focus();
            }
        }
        tip(ui, &around.union(response.clone()), self.tip);
        edit_menu(ui, &response, self.enabled, self.read_only, self.secret);
        response
    }
}

/// Which part of a long text is visible.
struct View {
    /// Place of the whole text, with the parts that are cut off.
    rect: Rect,
    offset: f32,
}

/// Width of the text as it is painted.
fn painted_width(ui: &Ui, text: &str, secret: bool, font: Font) -> f32 {
    if secret {
        text::width(ui.painter(), &"\u{2022}".repeat(text.chars().count()), font)
    } else {
        text::width(ui.painter(), text, font)
    }
}

impl View {
    fn new(ui: &Ui, id: egui::Id, text: &str, secret: bool, font: Font, inner: Rect) -> Self {
        let width = (painted_width(ui, text, secret, font).ceil() + 2.0).max(inner.width());
        let most = width - inner.width();
        let known: Option<(f32, usize)> = ui.data(|data| data.get_temp(id.with("view")));
        let known = known.filter(|(_, length)| *length == text.len());
        if known.is_none()
            && let Some(mut state) = TextEdit::load_state(ui.ctx(), id)
        {
            // The text was not typed, so the cursor goes to its end.
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
            state.store(ui.ctx(), id);
        }
        let offset = known.map_or(most, |(offset, _)| offset.min(most));
        let rect = Rect::from_min_size(inner.min - vec2(offset, 0.0), vec2(width, inner.height()));
        Self { rect, offset }
    }

    /// Moves the text so that the cursor stays visible.
    fn follow_cursor(&self, ui: &Ui, id: egui::Id, text: &str, secret: bool, font: Font, inner: Rect) {
        let cursor = TextEdit::load_state(ui.ctx(), id).and_then(|state| state.cursor.char_range());
        let index = cursor.map_or(usize::MAX, |cursor| cursor.primary.index.0);
        let before: String = text.chars().take(index).collect();
        let x = painted_width(ui, &before, secret, font).ceil();
        let offset = self.offset.max(x + 2.0 - inner.width()).max(0.0).min(x);
        if offset != self.offset {
            ui.ctx().request_repaint();
        }
        ui.data_mut(|data| data.insert_temp(id.with("view"), (offset, text.len())));
    }
}

/// What the menu of a text field does.
#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

/// Where the open menu of a field rests between two frames.
fn menu_slot(field: egui::Id) -> egui::Id {
    field.with("menu").with("open")
}

/// Gives the keys to the open menu of a field, otherwise they would also move the cursor in its text.
fn menu_first(ui: &Ui, field: egui::Id) {
    let slot = menu_slot(field);
    if let Some(mut open) = ui.data(|data| data.get_temp::<Shared<OpenMenu<Edit>>>(slot)).and_then(Shared::take) {
        open.take_keys(ui);
        ui.data_mut(|data| data.insert_temp(slot, Shared::new(open)));
    }
}

/// Opens the usual menu of text fields with a right click.
fn edit_menu(ui: &Ui, response: &Response, enabled: bool, read_only: bool, secret: bool) {
    let slot = response.id.with("menu");
    let at = ui.data(|data| data.get_temp::<egui::Pos2>(slot));
    if response.secondary_clicked() && enabled {
        let at = response.interact_pointer_pos().unwrap_or(response.rect.left_bottom());
        ui.data_mut(|data| data.insert_temp(slot, at));
        response.request_focus();
        ui.ctx().request_repaint();
        return;
    }
    let Some(at) = at else { return };
    let state = TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
    let selected = state.cursor.char_range().is_some_and(|range| !range.is_empty());
    let mut menu = Menu::default();
    if !read_only {
        menu.add("Undo", Edit::Undo).shortcut("Ctrl+Z");
        menu.add("Redo", Edit::Redo).shortcut("Ctrl+Y");
        menu.line();
        menu.add("Cut", Edit::Cut).shortcut("Ctrl+X").enabled(selected && !secret);
    }
    menu.add("Copy", Edit::Copy).shortcut("Ctrl+C").enabled(selected && !secret);
    if !read_only {
        menu.add("Paste", Edit::Paste).shortcut("Ctrl+V");
        menu.add("Delete", Edit::Delete).enabled(selected);
    }
    menu.line();
    menu.add("Select All", Edit::SelectAll).shortcut("Ctrl+A");
    let open_slot = menu_slot(response.id);
    let open = ui
        .data(|data| data.get_temp::<Shared<OpenMenu<Edit>>>(open_slot))
        .and_then(Shared::take)
        .unwrap_or_else(|| OpenMenu::new(menu, at));
    response.request_focus();
    match open.show(ui) {
        MenuResult::Open(open) => {
            ui.data_mut(|data| data.insert_temp(open_slot, Shared::new(open)));
        }
        MenuResult::Closed => {
            ui.data_mut(|data| data.remove_temp::<egui::Pos2>(slot));
        }
        MenuResult::Picked(edit) => {
            ui.data_mut(|data| data.remove_temp::<egui::Pos2>(slot));
            let key = |key: Key, modifiers: egui::Modifiers| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            match edit {
                Edit::Undo => inject(ui.ctx(), key(Key::Z, egui::Modifiers::COMMAND)),
                Edit::Redo => inject(ui.ctx(), key(Key::Y, egui::Modifiers::COMMAND)),
                Edit::Cut => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCut),
                Edit::Copy => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestCopy),
                Edit::Paste => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
                Edit::Delete => inject(ui.ctx(), key(Key::Delete, egui::Modifiers::NONE)),
                Edit::SelectAll => inject(ui.ctx(), key(Key::A, egui::Modifiers::COMMAND)),
            }
        }
    }
}

/// Lets something that cannot be cloned rest in the memory of the interface.
struct Shared<T>(std::sync::Arc<std::sync::Mutex<Option<T>>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Shared<T> {
    fn new(value: T) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(Some(value))))
    }

    fn take(self) -> Option<T> {
        self.0.lock().ok()?.take()
    }
}

/// Several lines of text.
pub struct TextArea<'a> {
    text: &'a mut String,
    salt: IdSalt,
    placeholder: &'a str,
    font: Font,
    read_only: bool,
    focus: bool,
}

impl<'a> TextArea<'a> {
    pub fn new(salt: impl AsIdSalt, text: &'a mut String) -> Self {
        Self {
            text,
            salt: IdSalt::new(("text", salt)),
            placeholder: "",
            font: Font::mono(11.0),
            read_only: false,
            focus: false,
        }
    }

    pub fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = placeholder;
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn show(self, ui: &mut Ui, rect: Rect) -> Response {
        let s = style();
        let id = ui.scope_id().with(self.salt);
        menu_first(ui, id);
        let focused = ui.memory(|memory| memory.has_focus(id));
        framed(ui.painter(), rect, s.input, if focused { s.accent } else { s.line });
        let inner = rect.shrink(1.0);
        let slot = id.with("length");
        let length = ui.data(|data| data.get_temp::<f32>(slot)).unwrap_or(0.0);
        let scroll = Scroll::vertical(ui, self.salt, inner, length + 8.0);
        let view = scroll.view;
        let width = view.width() - 8.0;
        let origin = scroll.origin() + vec2(4.0, 4.0);
        if self.text.is_empty() && !self.placeholder.is_empty() {
            for (index, line) in crate::core::language::shown(self.placeholder).lines().enumerate() {
                let row = area(origin.x, origin.y + index as f32 * self.font.line_height(), width, 0.0);
                text::finished(ui.painter(), row, Align2::LEFT_TOP, line, self.font, s.text.gamma_multiply(0.5));
            }
        }
        let mut shown;
        let content: &mut String = if self.read_only {
            shown = self.text.clone();
            &mut shown
        } else {
            &mut *self.text
        };
        let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
            let format = TextFormat {
                font_id: self.font.id(),
                color: s.text,
                line_height: Some(self.font.line_height()),
                ..Default::default()
            };
            let mut job = LayoutJob::single_section(text.as_str().to_owned(), format);
            job.wrap.max_width = width;
            ui.painter().layout_job(job)
        };
        let edit = TextEdit::multiline(content)
            .id(id)
            .font(self.font.id())
            .layouter(&mut layout)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(width)
            .desired_rows(1);
        let around = ui.interact(view, id.with("around"), Sense::CLICK);
        let response = clipped(ui, self.salt, view, |ui| {
            let least = area(origin.x, origin.y, width, (view.height() - 8.0).max(length));
            ui.put(area(least.min.x, least.min.y, width, 1.0), edit)
        });
        ui.data_mut(|data| data.insert_temp(slot, response.rect.height()));
        if self.focus || around.clicked() {
            response.request_focus();
        }
        scroll.finish(ui);
        edit_menu(ui, &response, true, self.read_only, false);
        response
    }
}

/// A number the user can type, or change with the arrow keys and the mouse wheel.
pub struct NumberField<'a> {
    salt: IdSalt,
    range: RangeInclusive<f64>,
    step: f64,
    decimals: usize,
    suffix: std::borrow::Cow<'a, str>,
    font: Font,
    enabled: bool,
    tip: &'a str,
    arrows: bool,
    /// Radius of the corners when there is a border on all sides.
    border: Option<f32>,
    underlined: bool,
}

impl<'a> NumberField<'a> {
    pub fn new(salt: impl AsIdSalt, range: RangeInclusive<f64>) -> Self {
        Self {
            salt: IdSalt::new(("number", salt)),
            range,
            step: 1.0,
            decimals: 0,
            suffix: "".into(),
            font: FIELD_FONT,
            enabled: true,
            tip: "",
            arrows: false,
            border: None,
            underlined: false,
        }
    }

    /// Only with a line below the number.
    pub fn underlined(mut self) -> Self {
        self.underlined = true;
        self
    }

    /// With a full border and buttons that change the number.
    pub fn arrows(mut self) -> Self {
        (self.arrows, self.border) = (true, Some(0.0));
        self
    }

    /// With a border on all sides.
    pub fn boxed(mut self, radius: f32) -> Self {
        self.border = Some(radius);
        self
    }

    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = crate::core::language::shown(suffix);
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    fn format(&self, value: f64) -> String {
        format!("{value:.*}{}", self.decimals, self.suffix)
    }

    fn parse(&self, text: &str) -> Option<f64> {
        let text = text.trim().trim_end_matches(self.suffix.trim()).trim().replace(',', ".");
        let value: f64 = text.parse().ok()?;
        let scale = 10f64.powi(self.decimals as i32);
        value.is_finite().then(|| {
            ((value * scale).round() / scale).clamp(*self.range.start(), *self.range.end())
        })
    }

    /// Returns whether the user changed the value.
    pub fn show(self, ui: &mut Ui, rect: Rect, value: &mut f64) -> bool {
        let s = style();
        let id = ui.scope_id().with(self.salt);
        let id_of_field = ui.scope_id().with(Field::salt(self.salt));
        let before = *value;
        let slot = id.with("typed");
        menu_first(ui, id_of_field);
        let focused = ui.memory(|memory| memory.has_focus(id_of_field));
        if focused && self.enabled {
            let mut change = 0.0;
            ui.input_mut(|input| {
                for (key, by) in [(Key::ArrowUp, 1.0), (Key::ArrowDown, -1.0), (Key::PageUp, 10.0), (Key::PageDown, -10.0)] {
                    if input.consume_key(egui::Modifiers::NONE, key) {
                        change += by;
                    }
                }
            });
            if pointer_over(ui, rect) {
                // The page below does not move. Touchpads send parts of a tick.
                let slot = id.with("wheel");
                let mut turned = ui.data(|data| data.get_temp::<f32>(slot)).unwrap_or(0.0);
                ui.input_mut(|input| {
                    input.events.retain(|event| wheel_ticks(event).map(|ticks| turned += ticks).is_none());
                });
                change += f64::from(turned.trunc());
                ui.data_mut(|data| data.insert_temp(slot, turned.fract()));
            }
            if change != 0.0 {
                let typed = ui.data(|data| data.get_temp::<String>(slot));
                let current = typed.and_then(|typed| self.parse(&typed)).unwrap_or(*value);
                *value = (current + change * self.step).clamp(*self.range.start(), *self.range.end());
                ui.data_mut(|data| data.insert_temp(slot, self.format(*value)));
            }
        }
        // While typing the text may be incomplete, afterwards it shows the value again.
        let mut typed = ui
            .data(|data| data.get_temp::<String>(slot))
            .filter(|_| focused)
            .unwrap_or_else(|| self.format(*value));

        let mut field = Field::new(self.salt, &mut typed).font(self.font).enabled(self.enabled).bare().tip(self.tip);
        if let Some(radius) = self.border {
            let line = egui::Stroke::new(1.0, if focused && self.arrows { s.accent } else { s.line });
            let radius = radius.max(s.corner(rect.height()));
            ui.painter().rect(rect, radius, s.input, line, egui::StrokeKind::Inside);
            field = if self.arrows { field.indent(14.0).reserve(24.0) } else { field.indent(12.0) };
        } else if s.modern {
            framed(ui.painter(), rect, s.panel, if focused { s.accent } else { s.line });
        } else if self.underlined {
            let line = if focused { s.accent } else { s.text.gamma_multiply(0.5) };
            let width = if focused { 2.0 } else { 1.0 };
            let bottom = area(rect.min.x + 3.0, rect.max.y - 1.0 - width, rect.width() - 6.0, width);
            ui.painter().rect_filled(bottom, 0.0, if self.enabled { line } else { s.line });
        } else {
            ui.painter().rect_filled(rect, 4.0, s.input);
            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, s.line), egui::StrokeKind::Inside);
            let line = if focused { s.accent } else { s.muted.gamma_multiply(0.75) };
            let width = if focused { 2.0 } else { 1.0 };
            let bottom = area(rect.min.x + 1.0, rect.max.y - width, rect.width() - 2.0, width);
            ui.painter().rect_filled(bottom, 0.0, line);
        }
        let response = field.show(ui, rect);
        if self.arrows {
            let clicks = arrow_buttons(ui, id, rect, self.enabled);
            if clicks != 0.0 {
                let current = self.parse(&typed).unwrap_or(*value);
                *value = (current + clicks * self.step).clamp(*self.range.start(), *self.range.end());
                typed = self.format(*value);
                ui.data_mut(|data| data.insert_temp(slot, typed.clone()));
                response.request_focus();
            }
        }
        if response.gained_focus() {
            // Everything but the unit is selected, so typing replaces the number.
            let mut state = TextEdit::load_state(ui.ctx(), id_of_field).unwrap_or_default();
            let digits = typed.chars().count() - self.suffix.chars().count();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(digits))));
            state.store(ui.ctx(), id_of_field);
        }
        if response.changed() {
            if let Some(new) = self.parse(&typed) {
                *value = new;
            }
            ui.data_mut(|data| data.insert_temp(slot, typed));
        }
        if response.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    id_of_field,
                    egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, ..Default::default() },
                );
            });
        } else {
            ui.data_mut(|data| data.remove_temp::<String>(slot));
        }
        *value != before
    }
}

/// Draws the buttons at the right end of a number field. Holding one repeats its step.
fn arrow_buttons(ui: &Ui, id: egui::Id, rect: Rect, enabled: bool) -> f64 {
    const WAIT: f64 = 0.5;
    const REPEAT: f64 = 0.06;
    let s = style();
    let mut steps = 0.0;
    for (index, change, x) in [(0, 1.0, rect.max.x - 30.0), (1, -1.0, rect.max.x - 17.0)] {
        let button = area(x, rect.min.y + 4.0, 12.0, rect.height() - 8.0);
        let id = id.with(("arrow", index));
        let response = ui.interact(button, id, if enabled { Sense::CLICK | Sense::DRAG } else { Sense::hover() });
        let color = if !enabled {
            s.line
        } else if response.hovered() {
            s.text
        } else {
            s.muted
        };
        let (center, way) = (button.center(), change as f32);
        let points = [vec2(-3.0, 1.5 * way), vec2(0.0, -1.5 * way), vec2(3.0, 1.5 * way)].map(|point| center + point);
        ui.painter().add(egui::Shape::line(points.to_vec(), egui::Stroke::new(1.1, color)));
        if !enabled || !response.is_pointer_button_down_on() {
            ui.data_mut(|data| data.remove_temp::<f64>(id));
            continue;
        }
        let now = ui.input(|input| input.time);
        let next = ui.data(|data| data.get_temp::<f64>(id));
        if next.is_none_or(|next| now >= next) {
            steps += change;
            let next = now + if next.is_none() { WAIT } else { REPEAT };
            ui.data_mut(|data| data.insert_temp(id, next));
        }
        ui.ctx().request_repaint();
    }
    steps
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers};

    use super::*;
    use crate::ui::headless::Headless;

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn the_tab_key_goes_from_field_to_field() {
        let mut window = Headless::new(vec2(300.0, 200.0), 1.0);
        let mut texts = [String::from("a"), String::new(), String::new()];
        let mut number = 5.0;
        let mut frame = |events: Vec<Event>| {
            let mut has_focus = Vec::new();
            window.run(events, |ui| {
                has_focus.clear();
                for (index, text) in texts.iter_mut().enumerate() {
                    let field = Field::new(index, text).clear_button().focus(index == 0 && number == 5.0);
                    has_focus.push(field.show(ui, area(10.0, 10.0 + 40.0 * index as f32, 200.0, 30.0)).has_focus());
                }
                NumberField::new("number", 0.0..=9.0).arrows().show(ui, area(10.0, 130.0, 200.0, 30.0), &mut number);
            });
            number = 6.0;
            has_focus.iter().position(|has_focus| *has_focus)
        };
        frame(Vec::new());
        assert_eq!(frame(Vec::new()), Some(0));
        for next in [Some(1), Some(2), None, Some(0)] {
            frame(vec![key(Key::Tab)]);
            assert_eq!(frame(Vec::new()), next);
        }
    }

    #[test]
    fn keys_do_not_reach_the_text_below_its_menu() {
        let mut window = Headless::new(vec2(300.0, 300.0), 1.0);
        let mut text = String::from("ab");
        let at = pos2(40.0, 25.0);
        let mut frame = |events: Vec<Event>| {
            window.run(events, |ui| {
                Field::new("text", &mut text).show(ui, area(10.0, 10.0, 200.0, 30.0));
            });
            text.clone()
        };
        let button = |button: egui::PointerButton, pressed: bool| Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(vec![button(egui::PointerButton::Secondary, pressed)]);
        }
        frame(Vec::new());
        // Without the menu the arrow key would move the cursor to the start of the text.
        for event in [key(Key::ArrowUp), Event::Text("x".into()), key(Key::Backspace), Event::Text(" ".into())] {
            assert_eq!(frame(vec![event]), "ab");
        }
        frame(vec![key(Key::Escape)]);
        frame(Vec::new());
        assert_eq!(frame(vec![Event::Text("c".into())]), "abc");
    }

    #[test]
    fn numbers_can_be_typed_and_changed_with_the_arrow_keys() {
        let mut window = Headless::new(vec2(300.0, 200.0), 1.0);
        let mut number = 60.0;
        let mut frame = |events: Vec<Event>| {
            window.run(events, |ui| {
                let field = NumberField::new("number", 5.0..=300.0).step(5.0).suffix(" s");
                field.show(ui, area(10.0, 10.0, 200.0, 30.0), &mut number);
            });
            number
        };
        frame(vec![key(Key::Tab)]);
        frame(Vec::new());
        // Shorter than the smallest number while it is typed.
        for (typed, value) in [("1", 5.0), ("2", 12.0), ("0", 120.0)] {
            assert_eq!(frame(vec![Event::Text(typed.into())]), value);
            assert_eq!(frame(Vec::new()), value);
        }
        frame(vec![key(Key::ArrowUp)]);
        assert_eq!(frame(Vec::new()), 125.0);
        frame(vec![key(Key::ArrowDown), key(Key::PageDown)]);
        assert_eq!(frame(Vec::new()), 70.0);

        let wheel = |lines: f32| Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(vec![Event::PointerMoved(pos2(250.0, 20.0)), wheel(1.0)]), 70.0, "next to the field");
        frame(vec![Event::PointerMoved(pos2(50.0, 20.0))]);
        for (lines, value) in [(2.0, 80.0), (-0.5, 80.0), (-0.5, 75.0), (-1.0, 70.0)] {
            assert_eq!(frame(vec![wheel(lines)]), value, "{lines}");
        }
        // Without the keyboard the wheel belongs to the page.
        frame(vec![key(Key::Escape)]);
        assert_eq!(frame(vec![wheel(1.0)]), 70.0);
    }
}
