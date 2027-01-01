//! Check boxes, radio buttons and sliders.

use std::ops::RangeInclusive;

use egui::{Align2, AsIdSalt, Color32, EventFilter, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::motion::animate;
use super::{area, tip};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text::{self, Elide};

const FONT: Font = Font::regular(11.0);
const BOX: f32 = 15.0;
const GAP: f32 = 6.0;

/// The clickable part of a check box or radio button.
fn interact(ui: &Ui, rect: Rect, label: &str, font: Font, enabled: bool) -> Response {
    let id = ui.scope_id().with(("choice", label));
    let width = (BOX + GAP + text::width(ui.painter(), label, font) + 2.0).min(rect.width());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    ui.interact(area(rect.min.x, rect.min.y, width, rect.height()), id, sense)
}

fn label(ui: &Ui, rect: Rect, label: &str, font: Font, color: Color32) {
    let rect = Rect::from_min_max(pos2(rect.min.x + BOX + GAP, rect.min.y), rect.max);
    text::label(ui.painter(), rect, Align2::LEFT_CENTER, label, font, color);
}

pub struct CheckBox<'a> {
    caption: &'a str,
    font: Font,
    color: Option<Color32>,
    enabled: bool,
    tip: &'a str,
}

impl<'a> CheckBox<'a> {
    pub fn new(caption: &'a str) -> Self {
        Self { caption, font: FONT, color: None, enabled: true, tip: "" }
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.tip = hint;
        self
    }

    /// Returns whether the user changed it.
    pub fn show(self, ui: &Ui, rect: Rect, checked: &mut bool) -> bool {
        let response = interact(ui, rect, self.caption, self.font, self.enabled);
        let changed = response.clicked();
        if changed {
            *checked = !*checked;
        }
        let s = style();
        let mark = area(rect.min.x, rect.min.y + ((rect.height() - BOX) / 2.0).round(), BOX, BOX);
        let (fill, line) = match (self.enabled, *checked) {
            (false, _) => (s.select, s.line),
            (true, true) => (s.accent_bright, s.accent_bright),
            (true, false) => (s.input, s.line),
        };
        super::framed(ui.painter(), mark, fill, line);
        let color = if self.enabled { self.color.unwrap_or(s.text) } else { s.muted };
        label(ui, rect, self.caption, self.font, color);
        tip(ui, &response, self.tip);
        changed
    }
}

/// Only the box, for controls that handle the mouse themselves.
pub fn tick(painter: &Painter, center: Pos2, checked: bool) {
    let s = style();
    let mark = area((center.x - BOX / 2.0).round(), (center.y - BOX / 2.0).round(), BOX, BOX);
    let (fill, line) = if checked { (s.accent_bright, s.accent_bright) } else { (s.input, s.line) };
    if !s.modern {
        return super::framed(painter, mark, fill, line);
    }
    let line = if checked { line } else { s.hover };
    painter.rect(mark, 4.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if checked {
        let points = [vec2(3.8, 7.8), vec2(6.4, 10.4), vec2(11.2, 5.0)].map(|at| mark.min + at);
        painter.add(egui::Shape::line(points.to_vec(), Stroke::new(1.6, s.on_accent)));
    }
}

/// The usual check box. Returns whether the user changed it.
pub fn check_box(ui: &Ui, rect: Rect, caption: &str, checked: &mut bool, enabled: bool, hint: &str) -> bool {
    CheckBox { enabled, tip: hint, ..CheckBox::new(caption) }.show(ui, rect, checked)
}

/// A name with a switch at the right end of the row, the check box of the modern interface.
/// Returns whether the user changed it.
pub fn switch(ui: &Ui, rect: Rect, caption: &str, on: &mut bool, enabled: bool, hint: &str) -> bool {
    let id = ui.scope_id().with(("choice", caption));
    let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let changed = response.clicked();
    if changed {
        *on = !*on;
    }
    let s = style();
    let part = animate(ui, id.with("switch"), if *on { 1.0 } else { 0.0 }, 0.12);
    let strength = if enabled { 1.0 } else { 0.45 };
    let mix = |off: Color32, on: Color32| off.lerp_to_gamma(on, part).gamma_multiply(strength);
    let track = area(rect.max.x - 34.0, (rect.center().y - 9.0).round(), 34.0, 18.0);
    let line = Stroke::new(1.0, mix(if response.hovered() { s.muted } else { s.hover }, s.accent));
    ui.painter().rect(track, 9.0, mix(s.select, s.accent), line, StrokeKind::Inside);
    let knob = pos2(track.min.x + 9.0 + 16.0 * part, track.center().y);
    ui.painter().circle_filled(knob, 5.5 + 0.5 * part, mix(s.muted, s.on_accent));
    let name = rect.with_max_x(track.min.x - 8.0);
    let color = if enabled { s.text } else { s.muted };
    text::elided(ui.painter(), name, Align2::LEFT_CENTER, caption, font(), color, Elide::Right);
    tip(ui, &response, hint);
    changed
}

fn font() -> Font {
    if style().modern { Font::regular(12.0) } else { FONT }
}

/// Size of a radio button.
fn mark(checked: bool) -> f32 {
    if checked && !style().modern { 17.0 } else { BOX }
}

/// Returns whether the user picked it.
pub fn radio(ui: &Ui, rect: Rect, caption: &str, checked: bool, enabled: bool, hint: &str) -> bool {
    let response = interact(ui, rect, caption, font(), enabled);
    let s = style();
    let size = mark(checked);
    let mark = area(rect.min.x, rect.min.y + ((rect.height() - size) / 2.0).floor(), size, size);
    if s.modern {
        let line = match (enabled, checked) {
            (false, _) => s.muted.gamma_multiply(0.45),
            (true, true) => s.accent,
            (true, false) => s.muted,
        };
        ui.painter().circle_stroke(mark.center(), 6.5, Stroke::new(1.5, line));
        if checked {
            ui.painter().circle_filled(mark.center(), 3.5, line);
        }
    } else if checked {
        ui.painter().rect(mark, 7.0, s.accent_bright, Stroke::new(2.0, s.input), StrokeKind::Inside);
    } else {
        ui.painter().rect(mark, 7.0, s.input, Stroke::new(1.0, s.line), StrokeKind::Inside);
    }
    let color = if enabled { s.text } else { s.muted };
    label(ui, rect.translate(vec2(size - BOX, 0.0)), caption, font(), color);
    tip(ui, &response, hint);
    response.clicked()
}

/// Radio buttons next to each other, each with its caption, whether it can be picked and
/// its hint. Returns the one the user picked.
pub fn radio_row(
    ui: &Ui,
    rect: Rect,
    choices: &[(&str, bool, &str)],
    selected: usize,
    gap: f32,
) -> Option<usize> {
    let mut picked = None;
    let mut left = rect.min.x;
    for (index, (caption, enabled, hint)) in choices.iter().enumerate() {
        let width = (mark(index == selected) + GAP + text::text_width(ui.ctx(), caption, font())).ceil();
        let place = area(left, rect.min.y, width, rect.height());
        if radio(ui, place, caption, index == selected, *enabled, hint) && index != selected {
            picked = Some(index);
        }
        left += width + gap;
    }
    picked
}

/// A horizontal slider for whole numbers. Returns whether the user changed it.
pub fn slider(
    ui: &Ui,
    salt: impl AsIdSalt,
    rect: Rect,
    value: &mut i32,
    range: RangeInclusive<i32>,
    step: i32,
) -> bool {
    const HANDLE: f32 = 12.0;
    let id = ui.scope_id().with(("slider", salt));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let (low, high) = (*range.start() as f32, *range.end() as f32);
    let room = rect.width() - HANDLE;
    let before = *value;
    if let Some(pointer) = response.interact_pointer_pos() {
        let part = ((pointer.x - rect.min.x - HANDLE / 2.0) / room).clamp(0.0, 1.0);
        *value = (low + part * (high - low)).round() as i32;
        response.request_focus();
    }
    if response.has_focus() {
        // Otherwise the arrow keys would also go to the next control.
        let arrows = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
        ui.input(|input| {
            for (key, change) in [
                (egui::Key::ArrowLeft, -step),
                (egui::Key::ArrowDown, -step),
                (egui::Key::ArrowRight, step),
                (egui::Key::ArrowUp, step),
            ] {
                if input.key_pressed(key) {
                    *value += change;
                }
            }
        });
    }
    *value = (*value).clamp(*range.start(), *range.end());

    let s = style();
    let middle = rect.min.y + (rect.height() / 2.0).floor();
    let left = rect.min.x + room * (*value as f32 - low) / (high - low).max(1.0);
    if s.modern {
        let knob = pos2(left + HANDLE / 2.0, middle);
        ui.painter().rect_filled(area(rect.min.x, middle - 2.0, rect.width(), 4.0), 2.0, s.select);
        ui.painter().rect_filled(area(rect.min.x, middle - 2.0, knob.x - rect.min.x, 4.0), 2.0, s.accent);
        ui.painter().circle_filled(knob, HANDLE / 2.0, s.accent);
        return *value != before;
    }
    ui.painter().rect_filled(area(rect.min.x, middle - 2.0, rect.width(), 4.0), 0.0, s.line);
    ui.painter().rect_filled(area(left.round(), middle - 6.0, HANDLE, 12.0), 0.0, s.accent);
    *value != before
}
