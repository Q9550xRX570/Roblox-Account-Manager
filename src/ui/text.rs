//! Single line labels, placed like the original does.
//!
//! What goes in is English and is painted in the language of the interface. Lines that are finished already, like the ones
//! of [`wrap`], are painted with [`paint_lines`]. Names and notes of the user are painted inside of [`verbatim`].

use std::sync::Arc;

use egui::epaint::TextShape;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Color32, Context, Galley, Painter, Pos2, Rect, Shape, Ui, Vec2, pos2, vec2};

use super::fonts::Font;
use crate::core::language::shown;
pub use crate::core::language::verbatim;

/// Where text that does not fit is shortened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elide {
    None,
    Middle,
    Right,
}

/// Lays out a finished line.
fn line(painter: &Painter, text: &str, font: Font, color: Color32) -> Arc<Galley> {
    painter.layout_no_wrap(text.to_owned(), font.id(), color)
}

fn line_width(painter: &Painter, text: &str, font: Font) -> f32 {
    line(painter, text, font, Color32::WHITE).size().x
}

pub fn galley(painter: &Painter, text: &str, font: Font, color: Color32) -> Arc<Galley> {
    line(painter, &shown(text), font, color)
}

pub fn width(painter: &Painter, text: &str, font: Font) -> f32 {
    line_width(painter, &shown(text), font)
}

/// Paints finished one-line text with its baseline at `y`.
pub fn paint_at(painter: &Painter, x: f32, baseline: f32, galley: Arc<Galley>, color: Color32) {
    let offset =
        galley.rows.first().and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y)).unwrap_or(0.0);
    painter.add(Shape::Text(TextShape::new(pos2(x, baseline - offset), galley, color)));
}

/// Paints one line inside `rect`. Returns the area the text covers.
pub fn label(painter: &Painter, rect: Rect, align: Align2, text: &str, font: Font, color: Color32) -> Rect {
    finished(painter, rect, align, &shown(text), font, color)
}

/// Like [`label`] for a line that is in the right language already.
pub fn finished(painter: &Painter, rect: Rect, align: Align2, text: &str, font: Font, color: Color32) -> Rect {
    let galley = line(painter, text, font, color);
    let pos = place(rect, align, galley.size().x, font);
    let area = Rect::from_min_size(pos, Vec2::new(galley.size().x, font.line_height()));
    if painter.clip_rect().intersects(area) {
        paint_at(painter, pos.x, pos.y + font.ascent(), galley, color);
    }
    area
}

/// Paints a small headline with some room between its letters, from the left.
pub fn spaced(painter: &Painter, rect: Rect, text: &str, font: Font, color: Color32) {
    let format = TextFormat { font_id: font.id(), color, extra_letter_spacing: 0.5, ..Default::default() };
    let galley = painter.layout_job(LayoutJob::single_section(shown(text).into_owned(), format));
    let pos = place(rect, Align2::LEFT_CENTER, galley.size().x, font);
    paint_at(painter, pos.x, pos.y + font.ascent(), galley, color);
}

/// Like [`label`], shortened with "…" when it is wider than `rect`.
pub fn elided(
    painter: &Painter,
    rect: Rect,
    align: Align2,
    text: &str,
    font: Font,
    color: Color32,
    elide: Elide,
) -> Rect {
    finished(painter, rect, align, &shorten(painter, text, font, rect.width(), elide), font, color)
}

fn place(rect: Rect, align: Align2, width: f32, font: Font) -> Pos2 {
    let x = match align.x() {
        Align::Min => rect.min.x,
        Align::Center => rect.min.x + (rect.width() - width) / 2.0,
        Align::Max => rect.max.x - width,
    };
    let y = match align.y() {
        Align::Min => rect.min.y,
        Align::Center => rect.min.y + font.center_in(rect.height()),
        Align::Max => rect.max.y - font.line_height(),
    };
    pos2(x, y)
}

/// Returns a finished line.
pub fn shorten(painter: &Painter, text: &str, font: Font, room: f32, elide: Elide) -> String {
    let text = &*shown(text);
    if elide == Elide::None || line_width(painter, text, font) <= room + 0.5 {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let build = |keep: usize| -> String {
        match elide {
            Elide::Middle => {
                let head = keep.div_ceil(2);
                let tail = keep - head;
                chars[..head].iter().chain(['…'].iter()).chain(&chars[chars.len() - tail..]).collect()
            }
            _ => chars[..keep].iter().chain(['…'].iter()).collect(),
        }
    };
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if line_width(painter, &build(middle), font) <= room {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    build(low)
}

/// Width of a text without a window, for the size of a dialog.
pub fn text_width(ctx: &Context, text: &str, font: Font) -> f32 {
    finished_width(ctx, &shown(text), font)
}

fn finished_width(ctx: &Context, text: &str, font: Font) -> f32 {
    let galley = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.id(), Color32::WHITE));
    galley.size().x.ceil()
}

/// Splits a text into finished lines that are at most `width` wide.
pub fn wrap(ctx: &Context, text: &str, font: Font, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in shown(text).split('\n') {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            let longer = format!("{line}{word}");
            if finished_width(ctx, longer.trim_end(), font) <= width {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line).trim_end().to_owned());
            }
            // A single word can be wider than the whole line, for example a path.
            for letter in word.chars() {
                line.push(letter);
                if finished_width(ctx, line.trim_end(), font) > width && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, letter.to_string()));
                }
            }
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

/// Paints finished lines of text from the top left corner of an area.
pub fn paint_lines(ui: &Ui, x: f32, y: f32, lines: &[String], font: Font, color: Color32) {
    for (index, line) in lines.iter().enumerate() {
        let row = Rect::from_min_size(pos2(x, y + index as f32 * font.line_height()), vec2(0.0, font.line_height()));
        finished(ui.painter(), row, Align2::LEFT_TOP, line, font, color);
    }
}
