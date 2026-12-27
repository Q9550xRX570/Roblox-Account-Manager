//! Message boxes and small questions.

use egui::{Align2, Color32, Key, Painter, Pos2, Shape, Stroke, Ui, Vec2, pos2, vec2};

use super::{ButtonRow, Dialog, paint_lines, text_width, wrap};
use crate::core::Failure;
use crate::features::diagnostics;
use crate::ui::app::{Action, App, Core};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{FIELD_FONT, Field, TextArea, area, combo};

const FONT: Font = FIELD_FONT;
const MARGIN: f32 = 11.0;
const TEXT_LEFT: f32 = 62.0;
/// Longer lines are wrapped.
const WIDEST: f32 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Symbol {
    Information,
    Question,
    Warning,
    Error,
}

/// What a button of a message does.
enum Press {
    Close(Option<Action>),
    Copy(fn(&Message) -> String),
    ToggleDetails,
}

pub struct Message {
    title: String,
    text: String,
    more: String,
    details: String,
    symbol: Symbol,
    buttons: Vec<(String, Press)>,
    default: usize,
    /// The button that means the same as closing the window.
    refusal: usize,
    show_details: bool,
    opened: bool,
}

impl Message {
    fn new(symbol: Symbol, title: &str, text: impl Into<String>) -> Self {
        Self {
            title: title.to_owned(),
            text: text.into(),
            more: String::new(),
            details: String::new(),
            symbol,
            buttons: vec![("OK".into(), Press::Close(None))],
            default: 0,
            refusal: 0,
            show_details: false,
            opened: false,
        }
    }

    pub fn information(title: &str, text: impl Into<String>) -> Self {
        Self::new(Symbol::Information, title, text)
    }

    pub fn warning(title: &str, text: impl Into<String>) -> Self {
        Self::new(Symbol::Warning, title, text)
    }

    pub fn error(title: &str, text: impl Into<String>) -> Self {
        Self::new(Symbol::Error, title, text)
    }

    pub fn question(
        title: &str,
        text: impl Into<String>,
        yes_is_default: bool,
        yes: impl FnOnce(&mut App) + 'static,
    ) -> Self {
        let mut message = Self::new(Symbol::Question, title, text);
        message.buttons = vec![("Yes".into(), Press::Close(Some(Box::new(yes)))), ("No".into(), Press::Close(None))];
        message.default = usize::from(!yes_is_default);
        message.refusal = 1;
        message
    }

    /// A question about something that cannot be undone. The answer is no by default.
    pub fn warn_and_ask(title: &str, text: impl Into<String>, yes: impl FnOnce(&mut App) + 'static) -> Self {
        let mut message = Self::question(title, text, false, yes);
        message.symbol = Symbol::Warning;
        message
    }

    /// The default is no, closing the window does nothing.
    pub fn yes_no_cancel(
        title: &str,
        text: impl Into<String>,
        answer: impl FnOnce(&mut App, bool) + 'static,
    ) -> Self {
        // Only one of the two buttons is pressed.
        let answer = std::rc::Rc::new(std::cell::Cell::new(Some(answer)));
        let press = |yes: bool| {
            let answer = answer.clone();
            Press::Close(Some(Box::new(move |app: &mut App| {
                if let Some(answer) = answer.take() {
                    answer(app, yes);
                }
            })))
        };
        let mut message = Self::new(Symbol::Question, title, text);
        message.buttons =
            vec![("Yes".into(), press(true)), ("No".into(), press(false)), ("Cancel".into(), Press::Close(None))];
        message.default = 1;
        message.refusal = 2;
        message
    }

    /// Asks what to do with unsaved changes.
    pub fn unsaved(
        title: &str,
        text: impl Into<String>,
        save: impl FnOnce(&mut App) + 'static,
        discard: impl FnOnce(&mut App) + 'static,
    ) -> Self {
        let mut message = Self::new(Symbol::Warning, title, text);
        message.buttons = vec![
            ("Save".into(), Press::Close(Some(Box::new(save)))),
            ("Discard".into(), Press::Close(Some(Box::new(discard)))),
            ("Cancel".into(), Press::Close(None)),
        ];
        message.default = 2;
        message.refusal = 2;
        message
    }

    /// Runs `action` when the user does not agree to a question.
    pub fn otherwise(mut self, action: impl FnOnce(&mut App) + 'static) -> Self {
        self.buttons[1].1 = Press::Close(Some(Box::new(action)));
        self
    }

    /// Runs `action` when the message is closed.
    pub fn then(mut self, action: impl FnOnce(&mut App) + 'static) -> Self {
        self.buttons[0].1 = Press::Close(Some(Box::new(action)));
        self
    }

    pub fn failure(failure: &Failure) -> Self {
        let or = |text: &str, other: &str| {
            if text.is_empty() { other.to_owned() } else { text.to_owned() }
        };
        let mut message = Self::new(
            Symbol::Error,
            &or(&failure.title, "Operation Failed"),
            or(&failure.message, "The operation could not be completed."),
        );
        let mut more = Vec::new();
        if !failure.code.is_empty() {
            more.push(format!("Error code: {}", failure.code));
        }
        if failure.code == "UNEXPECTED_ERROR" {
            let path = diagnostics::session_log_path().map(|path| path.display().to_string());
            more.push(format!("Session log: {}", path.unwrap_or_else(|| "None".into())));
        }
        message.more = more.join("\n");
        message.details = diagnostics::redact(&failure.detail);
        if !message.details.is_empty() {
            message.buttons.push(("Show Details...".into(), Press::ToggleDetails));
        }
        message.buttons.push(("Copy Error Message".into(), Press::Copy(Self::copy_text)));
        message.buttons.push(("Copy Full Log".into(), Press::Copy(|_| session_log())));
        message
    }

    fn copy_text(&self) -> String {
        let mut lines = vec![self.title.clone(), self.text.clone()];
        lines.extend(self.more.lines().filter(|line| line.starts_with("Error code: ")).map(str::to_owned));
        if !self.details.is_empty() {
            lines.extend([String::new(), "Technical details:".into(), self.details.clone()]);
        }
        lines.join("\n")
    }

    fn layout(&self, ctx: &egui::Context) -> Layout {
        let natural = |text: &str| text.lines().map(|line| text_width(ctx, line, FONT)).fold(0.0, f32::max);
        let buttons: f32 =
            self.buttons.iter().map(|(label, _)| text_width(ctx, label, Font::regular(11.0)) + 18.0 + 6.0).sum();
        let content = natural(&self.text).max(natural(&self.more));
        let width = (TEXT_LEFT + content + MARGIN).min(WIDEST).max(buttons - 6.0 + 2.0 * MARGIN);
        let room = width - TEXT_LEFT - MARGIN;
        let text = wrap(ctx, &self.text, FONT, room);
        let mut bottom = MARGIN + text.len() as f32 * FONT.line_height() + 6.0;
        let more_top = bottom + 7.0;
        let more = if self.more.is_empty() { Vec::new() } else { wrap(ctx, &self.more, FONT, room) };
        if !more.is_empty() {
            bottom += more.len() as f32 * FONT.line_height() + 14.0 + 6.0;
        } else {
            bottom = (bottom + 6.0).max(MARGIN + 32.0 + 6.0);
        }
        let details = if self.show_details { 6.0 + 100.0 } else { 0.0 };
        Layout { size: vec2(width, bottom + 41.0 + MARGIN + details), text, more, more_top, buttons_top: bottom + 9.0 }
    }
}

struct Layout {
    size: Vec2,
    text: Vec<String>,
    more: Vec<String>,
    more_top: f32,
    buttons_top: f32,
}

fn session_log() -> String {
    diagnostics::flush_session_log();
    let Some(path) = diagnostics::session_log_path() else {
        return "The session log is unavailable.".into();
    };
    std::fs::read(&path).map_or_else(
        |error| format!("Failed to read the session log.\nPath: {}\nError: {error}", path.display()),
        |bytes| String::from_utf8_lossy(&bytes).into_owned(),
    )
}

impl Dialog for Message {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn size(&self, ctx: &egui::Context) -> Vec2 {
        self.layout(ctx).size
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let layout = self.layout(ui.ctx());
        let s = style();
        paint_symbol(ui.painter(), pos2(MARGIN, MARGIN), self.symbol);
        paint_lines(ui, TEXT_LEFT, MARGIN, &layout.text, FONT, s.text);
        paint_lines(ui, TEXT_LEFT, layout.more_top, &layout.more, FONT, s.text);

        let labels: Vec<&str> = self
            .buttons
            .iter()
            .map(|(label, press)| match press {
                Press::ToggleDetails if self.show_details => "Hide Details...",
                _ => label.as_str(),
            })
            .collect();
        let mut row = ButtonRow::compact(&labels).default(Some(self.default));
        if !self.opened {
            row.focus = Some(self.default);
        }
        let mut pressed = row.show(ui, layout.size.x - MARGIN, layout.buttons_top);
        self.opened = true;
        // The first letter is enough, like in every message box.
        for (key, name) in [(Key::Y, "Yes"), (Key::N, "No")] {
            if ui.input(|input| input.key_pressed(key))
                && let Some(index) = self.buttons.iter().position(|(label, _)| label == name)
            {
                pressed = Some(index);
            }
        }
        if self.show_details {
            let top = layout.buttons_top + 32.0 + 6.0;
            let rect = area(MARGIN, top, layout.size.x - 2.0 * MARGIN, 100.0);
            TextArea::new("details", &mut self.details).font(FONT).read_only().show(ui, rect);
        }
        let Some(index) = pressed else { return true };
        match &mut self.buttons[index].1 {
            Press::Close(action) => {
                if let Some(action) = action.take() {
                    core.act(action);
                }
                false
            }
            Press::Copy(text) => {
                let text = text(self);
                ui.ctx().copy_text(text);
                true
            }
            Press::ToggleDetails => {
                self.show_details = !self.show_details;
                true
            }
        }
    }

    fn dismiss(&mut self, core: &mut Core) -> bool {
        // Closing means the same as the only button or the one that says no.
        if let Press::Close(Some(action)) = std::mem::replace(&mut self.buttons[self.refusal].1, Press::Close(None)) {
            core.act(action);
        }
        true
    }
}

pub(crate) fn paint_warning(painter: &Painter, corner: Pos2) {
    paint_symbol(painter, corner, Symbol::Warning);
}

fn paint_symbol(painter: &Painter, corner: Pos2, symbol: Symbol) {
    let center = corner + vec2(16.0, 16.0);
    if symbol == Symbol::Warning {
        let points = [vec2(16.0, 3.5), vec2(29.0, 27.0), vec2(3.0, 27.0)].map(|point| corner + point);
        let yellow = Color32::from_rgb(0xFF, 0xC8, 0x3D);
        painter.add(Shape::convex_polygon(points.to_vec(), yellow, Stroke::new(3.0, yellow)));
        let dark = Color32::from_rgb(0x20, 0x1C, 0x10);
        painter.line_segment([center + vec2(0.0, -4.0), center + vec2(0.0, 4.0)], Stroke::new(2.6, dark));
        painter.circle_filled(center + vec2(0.0, 7.6), 1.7, dark);
        return;
    }
    let color = match symbol {
        Symbol::Error => Color32::from_rgb(0xD1, 0x34, 0x38),
        _ => Color32::from_rgb(0x00, 0x78, 0xD4),
    };
    painter.circle_filled(center, 15.0, color);
    let stroke = Stroke::new(2.6, Color32::WHITE);
    match symbol {
        Symbol::Error => {
            painter.line_segment([center - vec2(5.5, 5.5), center + vec2(5.5, 5.5)], stroke);
            painter.line_segment([center + vec2(5.5, -5.5), center + vec2(-5.5, 5.5)], stroke);
        }
        Symbol::Information => {
            painter.circle_filled(center - vec2(0.0, 7.0), 1.9, Color32::WHITE);
            painter.line_segment([center - vec2(0.0, 2.5), center + vec2(0.0, 8.0)], stroke);
        }
        Symbol::Question => {
            let arc = (0..=14).map(|step| {
                let angle = std::f32::consts::PI * (1.0 + step as f32 / 14.0 * 1.35);
                center + vec2(0.0, -3.2) + vec2(angle.cos(), angle.sin()) * 4.6
            });
            let mut line: Vec<Pos2> = arc.collect();
            line.push(center + vec2(0.0, 3.6));
            painter.add(Shape::line(line, stroke));
            painter.circle_filled(center + vec2(0.0, 8.0), 1.8, Color32::WHITE);
        }
        Symbol::Warning => {}
    }
}

/// Asks for one line of text.
pub struct Input {
    title: String,
    label: String,
    text: String,
    done: Option<Box<dyn FnOnce(&mut App, String)>>,
    opened: bool,
    secret: bool,
}

impl Input {
    pub fn new(title: &str, label: &str, text: &str, done: impl FnOnce(&mut App, String) + 'static) -> Self {
        Self { title: title.into(), label: label.into(), text: text.into(), done: Some(Box::new(done)), opened: false, secret: false }
    }

    /// Hides the text, for passwords.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
}

/// Narrowest content of the small question windows.
const NARROW: f32 = 178.0;

impl Dialog for Input {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn size(&self, ctx: &egui::Context) -> Vec2 {
        vec2(text_width(ctx, &self.label, FONT).max(NARROW) + 2.0 * MARGIN, 117.0)
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let width = self.size(ui.ctx()).x - 2.0 * MARGIN;
        text::label(
            ui.painter(),
            area(MARGIN, MARGIN, width, 17.0),
            Align2::LEFT_CENTER,
            &self.label,
            FONT,
            style().text,
        );
        let field = Field::new("text", &mut self.text).secret(self.secret).focus(!self.opened).select_all(!self.opened);
        field.show(ui, area(MARGIN, 34.0, width, 34.0));
        self.opened = true;
        match ButtonRow::compact(&["OK", "Cancel"]).show(ui, MARGIN + width, 74.0) {
            Some(0) => {
                if let Some(done) = self.done.take() {
                    let text = std::mem::take(&mut self.text);
                    core.act(move |app| done(app, text));
                }
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

/// Asks to pick one of several options.
pub struct Choice {
    title: String,
    label: String,
    options: Vec<String>,
    selected: usize,
    done: Option<Box<dyn FnOnce(&mut App, usize)>>,
}

impl Choice {
    pub fn new(
        title: &str,
        label: &str,
        options: Vec<String>,
        selected: usize,
        done: impl FnOnce(&mut App, usize) + 'static,
    ) -> Self {
        Self { title: title.into(), label: label.into(), options, selected, done: Some(Box::new(done)) }
    }

    fn label_height(&self) -> f32 {
        self.label.lines().count() as f32 * FONT.line_height()
    }
}

impl Dialog for Choice {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn size(&self, ctx: &egui::Context) -> Vec2 {
        let widest = self.label.lines().map(|line| text_width(ctx, line, FONT)).fold(NARROW, f32::max);
        // Room for the drop-down list, which stays inside of the window.
        let list = self.options.len() as f32 * 23.0;
        vec2(widest + 2.0 * MARGIN, 98.0 + self.label_height() + (list - 60.0).max(0.0))
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let width = self.size(ui.ctx()).x - 2.0 * MARGIN;
        let lines: Vec<String> = self.label.lines().map(str::to_owned).collect();
        paint_lines(ui, MARGIN, MARGIN, &lines, FONT, style().text);
        let top = MARGIN + self.label_height() + 6.0;
        let field = area(MARGIN, top, width, 32.0);
        if let Some(new) = combo(ui, "choice", field, &self.options, self.selected, FONT, true) {
            self.selected = new;
        }
        match ButtonRow::compact(&["OK", "Cancel"]).show(ui, MARGIN + width, top + 38.0) {
            Some(0) => {
                if let Some(done) = self.done.take() {
                    let selected = self.selected;
                    core.act(move |app| done(app, selected));
                }
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}
