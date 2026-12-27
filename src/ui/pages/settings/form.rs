//! Places controls below each other and connects them with the saved settings.

use std::ops::RangeInclusive;

use egui::{Align2, Color32, Pos2, Rect, Response, Sense, Ui, pos2};

use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{
    Button, FIELD_FONT, Field, Look, NumberField, area, button, check_box, radio, tip,
};

pub const GAP: f32 = 6.0;
pub const SIDE: f32 = 16.0;
pub const TOP: f32 = 14.0;
/// How far controls that belong to the one above are moved to the right.
pub const INDENT: f32 = 20.0;
/// Width of the names in front of fields.
const NAME: f32 = 78.0;

pub struct Form<'a> {
    pub core: &'a mut Core,
    pub ui: &'a mut Ui,
    origin: Pos2,
    pub width: f32,
    /// Where the next control starts.
    next: f32,
}

/// A number that is saved as soon as it changes.
pub struct Number<'a> {
    pub key: &'a str,
    pub caption: &'a str,
    pub hint: &'a str,
    pub default: f64,
    pub range: RangeInclusive<f64>,
    pub step: f64,
    pub decimals: usize,
    pub suffix: &'a str,
    pub width: f32,
    pub indent: f32,
    pub enabled: bool,
}

impl Default for Number<'_> {
    fn default() -> Self {
        Self {
            key: "",
            caption: "",
            hint: "",
            default: 0.0,
            range: 0.0..=1.0,
            step: 1.0,
            decimals: 0,
            suffix: "",
            width: 80.0,
            indent: 0.0,
            enabled: true,
        }
    }
}

impl<'a> Form<'a> {
    pub fn new(core: &'a mut Core, ui: &'a mut Ui, origin: Pos2, width: f32) -> Self {
        let origin = pos2(origin.x + SIDE, origin.y);
        Self {
            core,
            ui,
            origin,
            width: width - 2.0 * SIDE,
            next: TOP,
        }
    }

    /// Height of everything together.
    pub fn height(&self) -> f32 {
        self.next - GAP + TOP
    }

    /// Room for the next control.
    pub fn row(&mut self, height: f32) -> Rect {
        let rect = area(self.origin.x, self.origin.y + self.next, self.width, height);
        self.next += height + GAP;
        rect
    }

    /// Room for something that belongs to the control above.
    pub fn inner_row(&mut self, height: f32) -> Rect {
        let row = self.row(height);
        row.with_min_x(row.min.x + INDENT)
    }

    pub fn section(&mut self, title: &str) {
        let row = self.row(20.0);
        let row = Rect::from_min_max(pos2(row.min.x + 2.0, row.min.y + 8.0), row.max);
        text::spaced(
            self.ui.painter(),
            row,
            title,
            Font::bold(9.0),
            style().muted,
        );
    }

    /// A small explanation over the whole width.
    pub fn about(&mut self, words: &str) {
        let color = style().muted;
        self.words(words, color);
    }

    pub fn words(&mut self, words: &str, color: Color32) {
        let font = Font::regular(10.0);
        let lines = text::wrap(self.ui.ctx(), words, font, self.width);
        let row = self.row(14.0 + (lines.len().max(1) - 1) as f32 * 13.0);
        for (index, line) in lines.iter().enumerate() {
            let place = area(
                row.min.x,
                row.min.y + (index as f32 * 13.3).floor(),
                self.width,
                14.0,
            );
            text::label(
                self.ui.painter(),
                place,
                Align2::LEFT_CENTER,
                line,
                font,
                color,
            );
        }
    }

    /// The name of a control, on its left side.
    pub fn caption(&mut self, row: Rect, caption: &str, hint: &str) -> Rect {
        let place = text::label(
            self.ui.painter(),
            row,
            Align2::LEFT_CENTER,
            caption,
            FIELD_FONT,
            style().text,
        );
        if !hint.is_empty() {
            let place = area(row.min.x, row.min.y, place.width(), row.height());
            let response = self.ui.interact(
                place,
                self.ui.scope_id().with(("caption", caption)),
                Sense::hover(),
            );
            tip(self.ui, &response, hint);
        }
        place
    }

    /// A row for a field with a name in front of it. Returns the room of the field.
    pub fn named_row(&mut self, caption: &str, hint: &str) -> Rect {
        let row = self.inner_row(34.0);
        self.caption(row, caption, hint);
        row.with_min_x(row.min.x + NAME + GAP)
    }

    /// Divides a row into a field and a button behind it.
    pub fn split(row: Rect, button: f32) -> (Rect, Rect) {
        let left = row.max.x - button;
        (
            row.with_max_x(left - GAP),
            area(left, row.min.y + 1.0, button, 32.0),
        )
    }

    /// A text field with the look of this page.
    pub fn field<'t>(
        &mut self,
        rect: Rect,
        salt: &str,
        text: &'t mut String,
        change: impl FnOnce(Field<'t>) -> Field<'t>,
    ) -> Response {
        change(Field::new(salt, text).hollow()).show(self.ui, rect)
    }

    /// A text field for a setting.
    pub fn text_setting(
        &mut self,
        rect: Rect,
        key: &str,
        text: &mut String,
        placeholder: &str,
        enabled: bool,
    ) {
        if self
            .field(rect, key, text, |field| {
                field.placeholder(placeholder).enabled(enabled)
            })
            .changed()
        {
            self.core.save_setting(key, text.as_str());
        }
    }

    /// Returns the new state when the user changed it.
    pub fn check_box(
        &mut self,
        caption: &str,
        on: bool,
        enabled: bool,
        hint: &str,
    ) -> Option<bool> {
        let row = self.row(15.0);
        let mut new = on;
        check_box(self.ui, row, caption, &mut new, enabled, hint).then_some(new)
    }

    /// A check box for a setting. Returns the new state when the user changed it.
    pub fn setting(&mut self, key: &str, default: bool, caption: &str, hint: &str) -> Option<bool> {
        let on = self.core.settings.flag(key, default);
        let new = self.check_box(caption, on, true, hint)?;
        self.core.save_setting(key, new);
        Some(new)
    }

    /// One of several options below each other. Returns whether the user picked it.
    pub fn option(&mut self, caption: &str, picked: bool, hint: &str) -> bool {
        let row = self.row(if picked { 17.0 } else { 15.0 });
        radio(self.ui, row, caption, picked, true, hint) && !picked
    }

    /// Returns the new number when the user changed it.
    pub fn number(&mut self, number: Number) -> Option<f64> {
        let row = self.row(28.0);
        let settings = &self.core.settings;
        let before = settings.number(number.key, number.default, number.range.clone());
        self.caption(
            row.with_min_x(row.min.x + number.indent),
            number.caption,
            number.hint,
        );
        let place = Rect::from_min_max(pos2(row.max.x - number.width, row.min.y), row.max);
        let field = NumberField::new(number.key, number.range)
            .step(number.step)
            .decimals(number.decimals)
            .suffix(number.suffix)
            .enabled(number.enabled)
            .underlined();
        let mut value = before;
        if !field.show(self.ui, place, &mut value) {
            return None;
        }
        if number.decimals == 0 {
            self.core.save_setting(number.key, value as i64);
        } else {
            self.core.save_setting(number.key, value);
        }
        Some(value)
    }

    /// A button over the whole width.
    pub fn wide_button<'t>(
        &mut self,
        caption: &'t str,
        change: impl FnOnce(Button<'t>) -> Button<'t>,
    ) -> Response {
        let row = self.row(32.0);
        self.button_at(row, caption, change)
    }

    /// A button with the look of this page.
    pub fn button_at<'t>(
        &mut self,
        rect: Rect,
        caption: &'t str,
        change: impl FnOnce(Button<'t>) -> Button<'t>,
    ) -> Response {
        change(button(caption).look(Look::Clear).left()).show(self.ui, rect)
    }
}
