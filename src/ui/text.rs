//! Single line labels, placed like the original does.

use std::sync::Arc;

use egui::{Align, Align2, Color32, Galley, Painter, Pos2, Rect, Shape, Vec2, epaint::TextShape, pos2};

use super::fonts::Font;

/// Where text that does not fit is shortened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elide {
    None,
    Middle,
    Right,
}

pub fn galley(painter: &Painter, text: &str, font: Font, color: Color32) -> Arc<Galley> {
    painter.layout_no_wrap(text.to_owned(), font.id(), color)
}

pub fn width(painter: &Painter, text: &str, font: Font) -> f32 {
    galley(painter, text, font, Color32::WHITE).size().x
}

/// Paints finished one-line text with its baseline at `y`.
pub fn paint_at(painter: &Painter, x: f32, baseline: f32, galley: Arc<Galley>, color: Color32) {
    let offset = galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or(0.0);
    painter.add(Shape::Text(TextShape::new(pos2(x, baseline - offset), galley, color)));
}

/// Paints one line inside `rect`. Returns the area the text covers.
pub fn label(
    painter: &Painter,
    rect: Rect,
    align: Align2,
    text: &str,
    font: Font,
    color: Color32,
) -> Rect {
    let galley = galley(painter, text, font, color);
    let pos = place(rect, align, galley.size().x, font);
    let area = Rect::from_min_size(pos, Vec2::new(galley.size().x, font.line_height()));
    if painter.clip_rect().intersects(area) {
        paint_at(painter, pos.x, pos.y + font.ascent(), galley, color);
    }
    area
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
    label(painter, rect, align, &shorten(painter, text, font, rect.width(), elide), font, color)
}

fn place(rect: Rect, align: Align2, width: f32, font: Font) -> Pos2 {
    let x = match align.x() {
        Align::Min => rect.min.x,
        Align::Center => rect.min.x + (rect.width() - width) / 2.0,
        Align::Max => rect.max.x - width,
    };
    let free = rect.height() - font.line_height();
    let y = match align.y() {
        Align::Min => rect.min.y,
        Align::Center => rect.min.y + (free / 2.0).floor(),
        Align::Max => rect.min.y + free,
    };
    pos2(x, y)
}

pub fn shorten(painter: &Painter, text: &str, font: Font, room: f32, elide: Elide) -> String {
    if elide == Elide::None || width(painter, text, font) <= room + 0.5 {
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
        if width(painter, &build(middle), font) <= room {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    build(low)
}
