//! Colored lines of text that can be selected and copied.

use std::collections::VecDeque;
use std::sync::Arc;

use egui::epaint::TextShape;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, Event, Galley, Id, Pos2, Rect, Sense, Shape, Ui, pos2, vec2};

use super::framed;
use super::scroll::{Scroll, clipped};
use crate::ui::fonts::Font;
use crate::ui::style::style;

const FONT: Font = Font::mono(11.0);
/// Border, padding and document margin of the original.
const MARGIN: f32 = 9.0;

struct Line {
    text: String,
    color: Option<Color32>,
    /// Height at the width of the view, 0 until it was measured.
    height: f32,
}

/// A position between two letters. Lines are counted from the first one ever added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    line: usize,
    letter: usize,
}

pub struct LogView {
    lines: VecDeque<Line>,
    /// How many lines were removed at the start.
    removed: usize,
    most: usize,
    width: f32,
    news: bool,
    /// Height of the visible lines that were removed since the last frame.
    dropped: f32,
    /// The offset that showed the last line in the last frame.
    end: f32,
    /// Where the selection began and where it ends.
    selection: Option<(Place, Place)>,
}

impl LogView {
    /// Keeps the last `most` lines.
    pub fn new(most: usize) -> Self {
        let (width, news, dropped, end) = Default::default();
        Self { lines: VecDeque::new(), removed: 0, most, width, news, dropped, end, selection: None }
    }

    pub fn push(&mut self, text: &str, color: Option<Color32>) {
        for text in text.split('\n') {
            self.lines.push_back(Line { text: text.to_owned(), color, height: 0.0 });
        }
        while self.lines.len() > self.most {
            self.dropped += self.lines.pop_front().map_or(0.0, |line| line.height);
            self.removed += 1;
        }
        self.news = true;
    }

    pub fn clear(&mut self) {
        self.removed += self.lines.len();
        self.lines.clear();
        self.selection = None;
    }

    /// Everything, one line below the other.
    pub fn text(&self) -> String {
        self.lines.iter().flat_map(|line| [line.text.as_str(), "\n"]).collect()
    }

    fn layout(&self, ui: &Ui, line: &Line) -> Arc<Galley> {
        let color = line.color.unwrap_or(style().text);
        let format =
            TextFormat { font_id: FONT.id(), color, line_height: Some(FONT.line_height()), ..Default::default() };
        let mut job = LayoutJob::single_section(line.text.clone(), format);
        job.wrap = TextWrapping { max_width: self.width, ..Default::default() };
        ui.painter().layout_job(job)
    }

    fn measure(&mut self, ui: &Ui, width: f32) -> f32 {
        if self.width != width {
            self.width = width;
            self.lines.iter_mut().for_each(|line| line.height = 0.0);
        }
        for index in 0..self.lines.len() {
            if self.lines[index].height == 0.0 {
                let galley = self.layout(ui, &self.lines[index]);
                self.lines[index].height = galley.rows.len().max(1) as f32 * FONT.line_height();
            }
        }
        self.lines.iter().map(|line| line.height).sum()
    }

    /// The line at this height of the content, and where the line begins.
    fn line_at(&self, y: f32) -> (usize, f32) {
        let mut top = 0.0;
        for (index, line) in self.lines.iter().enumerate() {
            if y < top + line.height || index + 1 == self.lines.len() {
                return (index, top);
            }
            top += line.height;
        }
        (0, 0.0)
    }

    fn place_at(&self, ui: &Ui, origin: Pos2, pointer: Pos2) -> Option<Place> {
        let y = pointer.y - origin.y;
        let (index, top) = self.line_at(y);
        let line = self.lines.get(index)?;
        let end = Place { line: self.removed + index, letter: line.text.chars().count() };
        if y >= top + line.height {
            return Some(end);
        }
        let galley = self.layout(ui, line);
        let cursor = galley.cursor_from_pos(vec2(pointer.x - origin.x, y - top));
        Some(Place { letter: cursor.index.0, ..end })
    }

    /// The word around a place.
    fn word_at(&self, place: Place) -> (Place, Place) {
        let Some(line) = place.line.checked_sub(self.removed).and_then(|index| self.lines.get(index)) else {
            return (place, place);
        };
        let letters: Vec<char> = line.text.chars().collect();
        let part = |letter: char| letter.is_alphanumeric() || letter == '_';
        let same = |index: usize| {
            letters.get(place.letter).is_some_and(|under| part(*under) == part(letters[index]) && part(*under))
        };
        let mut start = place.letter;
        while start > 0 && same(start - 1) {
            start -= 1;
        }
        let mut end = place.letter;
        while end < letters.len() && same(end) {
            end += 1;
        }
        (Place { letter: start, ..place }, Place { letter: end, ..place })
    }

    fn selected(&self) -> Option<(Place, Place)> {
        let (a, b) = self.selection?;
        (a != b).then(|| (a.min(b), a.max(b)))
    }

    pub fn has_selection(&self) -> bool {
        self.selected().is_some()
    }

    pub fn selected_text(&self) -> String {
        let Some((start, end)) = self.selected() else { return String::new() };
        let mut parts = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            let number = self.removed + index;
            if number < start.line || number > end.line {
                continue;
            }
            let from = if number == start.line { start.letter } else { 0 };
            let to = if number == end.line { end.letter } else { usize::MAX };
            parts.push(line.text.chars().take(to).skip(from).collect::<String>());
        }
        parts.join("\n")
    }

    pub fn select_all(&mut self) {
        if let Some(last) = self.lines.back() {
            let end = Place { line: self.removed + self.lines.len() - 1, letter: last.text.chars().count() };
            self.selection = Some((Place { line: self.removed, letter: 0 }, end));
        }
    }

    /// Paints the lines. Returns where a menu should open.
    pub fn show(&mut self, ui: &mut Ui, id: Id, rect: Rect) -> Option<Pos2> {
        let s = style();
        let focused = ui.memory(|memory| memory.has_focus(id));
        framed(ui.painter(), rect, s.input, if focused { s.accent } else { s.line });
        // The bar takes its room only when it is needed, which can add rows.
        let inner = rect.shrink(1.0);
        let wide = inner.width() - 2.0 * (MARGIN - 1.0);
        let mut length = self.measure(ui, wide);
        let pad = 2.0 * (MARGIN - 1.0);
        if length + pad > inner.height() + 0.5 {
            length = self.measure(ui, wide - super::SCROLL_BAR);
        }
        let mut scroll = Scroll::vertical(ui, id, inner, length + pad);
        // New lines are followed, unless the user has scrolled up to read older ones.
        let dropped = std::mem::take(&mut self.dropped);
        let end = std::mem::replace(&mut self.end, scroll.limit());
        if std::mem::take(&mut self.news) {
            if scroll.rests_at(end) {
                scroll.to_end();
            } else if dropped > 0.0 {
                scroll.move_by(-dropped);
            }
        }
        let view = scroll.view;
        let origin = scroll.origin() + vec2(MARGIN - 1.0, MARGIN - 1.0);
        let response = ui.interact(view, id, Sense::click_and_drag());
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        self.pick(ui, &response, origin, &mut scroll);

        let selected = self.selected();
        clipped(ui, id.with("lines"), view, |ui| {
            let mut top = 0.0;
            for (index, line) in self.lines.iter().enumerate() {
                if scroll.shows(top + MARGIN, line.height) {
                    let at = pos2(origin.x, origin.y + top);
                    let galley = self.layout(ui, line);
                    self.paint_line(ui, at, &galley, selected, self.removed + index);
                }
                top += line.height;
            }
        });
        scroll.finish(ui);
        response.secondary_clicked().then(|| response.interact_pointer_pos()).flatten()
    }

    /// Selecting with the mouse and the keyboard.
    fn pick(&mut self, ui: &Ui, response: &egui::Response, origin: Pos2, scroll: &mut Scroll) {
        let primary = egui::PointerButton::Primary;
        if response.is_pointer_button_down_on()
            && ui.input(|input| input.pointer.button_down(primary))
            && let Some(pointer) = ui.input(|input| input.pointer.latest_pos())
            && let Some(place) = self.place_at(ui, origin, pointer)
        {
            if ui.input(|input| input.pointer.button_pressed(primary)) {
                response.request_focus();
                let start = self.selection.filter(|_| ui.input(|input| input.modifiers.shift));
                self.selection = Some((start.map_or(place, |(start, _)| start), place));
            } else if let Some((_, end)) = &mut self.selection {
                *end = place;
            }
            // Keeps scrolling while the mouse is held above or below.
            let beyond = (pointer.y - scroll.view.max.y).max(0.0) - (scroll.view.min.y - pointer.y).max(0.0);
            if beyond != 0.0 {
                scroll.move_by(beyond.clamp(-30.0, 30.0));
                ui.ctx().request_repaint();
            }
        }
        if response.double_clicked()
            && let Some((place, _)) = self.selection
        {
            self.selection = Some(self.word_at(place));
        }
        if response.triple_clicked()
            && let Some((place, _)) = self.selection
        {
            let start = Place { letter: 0, ..place };
            self.selection = Some((start, Place { letter: usize::MAX, ..place }));
        }
        if response.has_focus() {
            let copy = ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Copy)));
            if copy && self.has_selection() {
                ui.ctx().copy_text(self.selected_text());
            }
            if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
                self.select_all();
            }
        }
    }

    fn paint_line(&self, ui: &Ui, at: Pos2, galley: &Arc<Galley>, selected: Option<(Place, Place)>, number: usize) {
        let s = style();
        let painter = ui.painter();
        painter.add(Shape::Text(TextShape::new(at, galley.clone(), s.text)));
        let Some((start, end)) = selected.filter(|(start, end)| (start.line..=end.line).contains(&number)) else {
            return;
        };
        let first = if number == start.line { start.letter } else { 0 };
        let last = if number == end.line { end.letter } else { usize::MAX };
        let mut letter = 0;
        for (index, row) in galley.rows.iter().enumerate() {
            let count = row.glyphs.len();
            let (from, to) = (first.max(letter), last.min(letter + count));
            // Whole lines are marked to the right edge.
            let through = number < end.line && index + 1 == galley.rows.len();
            if from < to || through && from <= letter + count {
                let x = |letter_in_row: usize| galley_x(row, letter_in_row);
                let left = at.x + x(from - letter);
                let right = if through { ui.clip_rect().max.x } else { at.x + x(to - letter) };
                let top = at.y + index as f32 * FONT.line_height();
                let mark = Rect::from_min_max(pos2(left, top), pos2(right, top + FONT.line_height()));
                let painter = painter.with_clip_rect(mark.intersect(painter.clip_rect()));
                painter.rect_filled(mark, 0.0, s.select);
                let mut text = TextShape::new(at, galley.clone(), s.text);
                text.override_text_color = Some(s.text);
                painter.add(Shape::Text(text));
            }
            letter += count;
        }
    }
}

/// Left edge of a letter in its row.
fn galley_x(row: &egui::epaint::text::PlacedRow, letter: usize) -> f32 {
    match row.glyphs.get(letter) {
        Some(glyph) => glyph.pos.x,
        None => row.glyphs.last().map_or(0.0, |glyph| glyph.pos.x + glyph.advance_width),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::headless::Headless;
    use crate::ui::widgets::area;
    use crate::ui::widgets::motion::{Motion, set_motion};

    #[test]
    fn old_lines_are_dropped() {
        let mut log = LogView::new(2);
        log.push("one", None);
        log.push("two\nthree", None);
        assert_eq!(log.text(), "two\nthree\n");
        log.select_all();
        assert_eq!(log.selected_text(), "two\nthree");
        log.push("four", None);
        assert_eq!(log.selected_text(), "three");
        log.clear();
        assert_eq!(log.text(), "");
        assert!(!log.has_selection());
    }

    #[test]
    fn older_lines_stay_in_place_while_new_ones_arrive() {
        let mut window = Headless::new(vec2(400.0, 200.0), 1.0);
        let mut log = LogView::new(60);
        let mut frame = |log: &mut LogView, new: usize, events: Vec<Event>| {
            (0..new).for_each(|_| log.push("line", None));
            let mut offset = 0.0;
            window.run(events, |ui| {
                set_motion(ui.ctx(), Motion::Jump);
                let (id, rect) = (Id::unique("log"), area(0.0, 0.0, 400.0, 200.0));
                log.show(ui, id, rect);
                offset = Scroll::vertical(ui, id, rect, f32::MAX).offset();
            });
            offset
        };
        let wheel = |lines: f32| {
            let (unit, phase) = (egui::MouseWheelUnit::Line, egui::TouchPhase::Move);
            let (delta, modifiers) = (vec2(0.0, lines), egui::Modifiers::NONE);
            Event::MouseWheel { unit, delta, phase, source: egui::MouseWheelSource::Wheel, modifiers }
        };
        let height = FONT.line_height();
        let end = frame(&mut log, 50, vec![Event::PointerMoved(pos2(50.0, 50.0))]);
        assert!(end > 0.0);
        assert_eq!(frame(&mut log, 2, Vec::new()), end + 2.0 * height, "the end is followed");
        let above = frame(&mut log, 0, vec![wheel(3.0)]);
        assert_eq!(above, end + 2.0 * height - 144.0);
        assert_eq!(frame(&mut log, 8, Vec::new()), above);
        // Older lines are removed, so everything else moves up.
        assert_eq!(frame(&mut log, 3, Vec::new()), above - 3.0 * height);
        frame(&mut log, 0, vec![wheel(-100.0)]);
        assert_eq!(frame(&mut log, 1, Vec::new()), end + 10.0 * height);
        log.clear();
        frame(&mut log, 0, Vec::new());
        assert_eq!(frame(&mut log, 50, Vec::new()), end);
    }

    #[test]
    fn words_end_at_punctuation() {
        let mut log = LogView::new(5);
        log.push("[INFO] Account_1 started", None);
        let (start, end) = log.word_at(Place { line: 0, letter: 9 });
        log.selection = Some((start, end));
        assert_eq!(log.selected_text(), "Account_1");
    }
}
