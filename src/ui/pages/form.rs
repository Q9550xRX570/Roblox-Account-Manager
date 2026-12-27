//! Places controls below each other and connects them with the saved settings. In the modern
//! interface every section is a card.

use std::ops::{Range, RangeInclusive};

use egui::layers::ShapeIdx;
use egui::{Align2, Color32, Pos2, Rect, Response, Sense, Shape, Ui, pos2};

use super::modern;

use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Button, FIELD_FONT, Field, Look, NumberField, area, button, check_box, radio, switch, tip};

pub const GAP: f32 = 6.0;
pub const SIDE: f32 = 16.0;
pub const TOP: f32 = 14.0;
/// How far controls that belong to the one above are moved to the right.
pub const INDENT: f32 = 20.0;
/// Width of the names in front of fields.
const NAME: f32 = 78.0;

/// Room between two cards.
pub const CARD_GAP: f32 = 10.0;
/// From the border of a card to its controls.
const CARD_SIDE: f32 = 16.0;
const CARD_TOP: f32 = 12.0;
/// Forms this wide have two cards next to each other.
const TWO_COLUMNS: f32 = 560.0;

/// Names and fields are a little smaller in the modern interface.
pub fn font() -> Font {
    if style().modern { Font::regular(12.0) } else { FIELD_FONT }
}

/// The cards of a form.
struct Cards {
    left: f32,
    /// Width of one column.
    width: f32,
    /// Where the next card of every column starts.
    ends: Vec<f32>,
    /// The card that gets the controls: its columns, its top and its background, which is
    /// painted when the height is known.
    open: Option<(Range<usize>, f32, ShapeIdx)>,
}

impl Cards {
    fn new(left: f32, width: f32) -> Self {
        let columns = if width >= TWO_COLUMNS { 2 } else { 1 };
        let width = ((width + CARD_GAP) / columns as f32 - CARD_GAP).floor();
        Self { left, width, ends: vec![0.0; columns], open: None }
    }

    /// Left and right edge of some columns.
    fn sides(&self, columns: &Range<usize>) -> (f32, f32) {
        let step = self.width + CARD_GAP;
        (self.left + columns.start as f32 * step, self.left + columns.end as f32 * step - CARD_GAP)
    }

    fn end(&self, columns: Range<usize>) -> f32 {
        self.ends[columns].iter().copied().fold(0.0, f32::max)
    }
}

pub struct Form<'a> {
    pub core: &'a mut Core,
    pub ui: &'a mut Ui,
    origin: Pos2,
    pub width: f32,
    /// Where the next control starts.
    next: f32,
    /// Room below the last control.
    margin: f32,
    cards: Option<Cards>,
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
        if style().modern {
            return Self::without_margins(core, ui, origin, width);
        }
        let origin = pos2(origin.x + SIDE, origin.y);
        Self { core, ui, origin, width: width - 2.0 * SIDE, next: TOP, margin: TOP, cards: None }
    }

    /// Starts exactly at `origin`.
    pub fn without_margins(core: &'a mut Core, ui: &'a mut Ui, origin: Pos2, width: f32) -> Self {
        let cards = style().modern.then(|| Cards::new(origin.x, width));
        Self { core, ui, origin, width, next: 0.0, margin: 0.0, cards }
    }

    /// Call after the last control. Returns the height of everything together.
    pub fn finish(mut self) -> f32 {
        self.close_card();
        match &self.cards {
            Some(cards) => (cards.end(0..cards.ends.len()) - CARD_GAP).max(0.0),
            None => self.next - GAP + self.margin,
        }
    }

    fn close_card(&mut self) {
        let Some(cards) = &mut self.cards else { return };
        let Some((columns, top, background)) = cards.open.take() else { return };
        let end = self.next - GAP + CARD_TOP;
        let (left, right) = cards.sides(&columns);
        let rect = Rect::from_min_max(pos2(left, self.origin.y + top), pos2(right, self.origin.y + end));
        self.ui.painter().set(background, modern::card(rect, false, false));
        cards.ends[columns].fill(end + CARD_GAP);
    }

    /// The controls that follow are on a new card in these columns.
    fn open_card(&mut self, columns: Range<usize>) {
        self.close_card();
        let Some(cards) = &mut self.cards else { return };
        let top = cards.end(columns.clone());
        let (left, right) = cards.sides(&columns);
        self.origin.x = left + CARD_SIDE;
        self.width = right - left - 2.0 * CARD_SIDE;
        self.next = top + CARD_TOP;
        cards.open = Some((columns, top, self.ui.painter().add(Shape::Noop)));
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
        let indent = if self.cards.is_some() { 0.0 } else { INDENT };
        row.with_min_x(row.min.x + indent)
    }

    /// The name of the controls that follow. Its card is in the column with the most room.
    pub fn section(&mut self, title: &str) {
        self.close_card();
        if let Some(cards) = &mut self.cards {
            let column = (0..cards.ends.len()).min_by(|a, b| cards.ends[*a].total_cmp(&cards.ends[*b])).unwrap_or(0);
            self.open_card(column..column + 1);
        }
        self.title(title);
    }

    /// A section that is as wide as the whole form.
    pub fn wide_section(&mut self, title: &str) {
        if let Some(cards) = &self.cards {
            let columns = 0..cards.ends.len();
            self.open_card(columns);
        }
        self.title(title);
    }

    fn title(&mut self, title: &str) {
        if self.cards.is_some() {
            if !title.is_empty() {
                let row = self.row(14.0);
                text::spaced(self.ui.painter(), row, title, Font::bold(9.0), style().muted);
            }
            return;
        }
        let row = self.row(20.0);
        let row = Rect::from_min_max(pos2(row.min.x + 2.0, row.min.y + 8.0), row.max);
        text::spaced(self.ui.painter(), row, title, Font::bold(9.0), style().muted);
    }

    /// A small explanation over the whole width.
    pub fn about(&mut self, words: &str) {
        let color = style().muted;
        self.words(words, color);
    }

    /// Explains the option above.
    pub fn about_option(&mut self, words: &str) {
        self.next -= GAP - 1.0;
        self.lines(words, style().muted, 21.0);
    }

    pub fn words(&mut self, words: &str, color: Color32) {
        self.lines(words, color, 0.0);
    }

    fn lines(&mut self, words: &str, color: Color32, indent: f32) {
        let font = Font::regular(10.0);
        let width = self.width - indent;
        let lines = text::wrap(self.ui.ctx(), words, font, width);
        let row = self.row(14.0 + (lines.len().max(1) - 1) as f32 * 13.0);
        for (index, line) in lines.iter().enumerate() {
            let place = area(row.min.x + indent, row.min.y + (index as f32 * 13.3).floor(), width, 14.0);
            text::label(self.ui.painter(), place, Align2::LEFT_CENTER, line, font, color);
        }
    }

    /// The name of a control, on its left side.
    pub fn caption(&mut self, row: Rect, caption: &str, hint: &str) -> Rect {
        let place = text::label(self.ui.painter(), row, Align2::LEFT_CENTER, caption, font(), style().text);
        if !hint.is_empty() {
            let place = area(row.min.x, row.min.y, place.width(), row.height());
            let response = self.ui.interact(place, self.ui.scope_id().with(("caption", caption)), Sense::hover());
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
        (row.with_max_x(left - GAP), area(left, row.min.y + 1.0, button, 32.0))
    }

    /// A text field with the look of this page.
    pub fn field<'t>(
        &mut self,
        rect: Rect,
        salt: &str,
        text: &'t mut String,
        change: impl FnOnce(Field<'t>) -> Field<'t>,
    ) -> Response {
        change(Field::new(salt, text).font(font()).hollow()).show(self.ui, rect)
    }

    /// A text field for a setting.
    pub fn text_setting(&mut self, rect: Rect, key: &str, text: &mut String, placeholder: &str, enabled: bool) {
        if self.field(rect, key, text, |field| field.placeholder(placeholder).enabled(enabled)).changed() {
            self.core.save_setting(key, text.as_str());
        }
    }

    /// Returns the new state when the user changed it.
    pub fn check_box(&mut self, caption: &str, on: bool, enabled: bool, hint: &str) -> Option<bool> {
        let mut new = on;
        let changed = if self.cards.is_some() {
            let row = self.row(24.0);
            switch(self.ui, row, caption, &mut new, enabled, hint)
        } else {
            let row = self.row(15.0);
            check_box(self.ui, row, caption, &mut new, enabled, hint)
        };
        changed.then_some(new)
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
        self.option_if(caption, picked, true, hint)
    }

    /// An option that can only be picked when it is `enabled`.
    pub fn option_if(&mut self, caption: &str, picked: bool, enabled: bool, hint: &str) -> bool {
        let height = match (self.cards.is_some(), picked) {
            (true, _) => 22.0,
            (false, true) => 17.0,
            (false, false) => 15.0,
        };
        let row = self.row(height);
        radio(self.ui, row, caption, picked, enabled, hint) && !picked
    }

    /// A row with a name and room for its value at the right end. Returns that room.
    pub fn value_row(&mut self, caption: &str, hint: &str, width: f32, indent: f32) -> Rect {
        let row = self.row(28.0);
        let indent = if self.cards.is_some() { 0.0 } else { indent };
        self.caption(row.with_min_x(row.min.x + indent), caption, hint);
        row.with_min_x(row.max.x - width)
    }

    /// Returns the new number when the user changed it.
    pub fn number(&mut self, number: Number) -> Option<f64> {
        let settings = &self.core.settings;
        let before = settings.number(number.key, number.default, number.range.clone());
        let place = self.value_row(number.caption, number.hint, number.width, number.indent);
        let field = NumberField::new(number.key, number.range)
            .step(number.step)
            .decimals(number.decimals)
            .suffix(number.suffix)
            .font(font())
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
    pub fn wide_button<'t>(&mut self, caption: &'t str, change: impl FnOnce(Button<'t>) -> Button<'t>) -> Response {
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
        let button = button(caption).look(Look::Clear);
        change(if self.cards.is_some() { button } else { button.left() }).show(self.ui, rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_share_the_width() {
        let wide = Cards::new(100.0, 722.0);
        assert_eq!((wide.ends.len(), wide.width), (2, 356.0));
        assert_eq!((wide.sides(&(0..1)), wide.sides(&(1..2))), ((100.0, 456.0), (466.0, 822.0)));
        assert_eq!(wide.sides(&(0..2)), (100.0, 822.0));
        let narrow = Cards::new(0.0, 432.0);
        assert_eq!((narrow.ends.len(), narrow.sides(&(0..1))), (1, (0.0, 432.0)));
    }
}
