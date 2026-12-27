//! Check boxes, radio buttons and sliders.

use std::ops::RangeInclusive;

use egui::{Align2, AsIdSalt, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{area, tip};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;

const FONT: Font = Font::regular(11.0);
const BOX: f32 = 15.0;
const GAP: f32 = 6.0;

/// The clickable part of a check box or radio button.
fn interact(ui: &Ui, rect: Rect, label: &str, enabled: bool) -> Response {
    let id = ui.scope_id().with(("choice", label));
    let width = (BOX + GAP + text::width(ui.painter(), label, FONT) + 2.0).min(rect.width());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    ui.interact(area(rect.min.x, rect.min.y, width, rect.height()), id, sense)
}

fn label(ui: &Ui, rect: Rect, label: &str, enabled: bool) {
    let s = style();
    let rect = Rect::from_min_max(pos2(rect.min.x + BOX + GAP, rect.min.y), rect.max);
    let color = if enabled { s.text } else { s.muted };
    text::label(ui.painter(), rect, Align2::LEFT_CENTER, label, FONT, color);
}

/// Returns whether the user changed it.
pub fn check_box(ui: &Ui, rect: Rect, caption: &str, checked: &mut bool, enabled: bool, hint: &str) -> bool {
    let response = interact(ui, rect, caption, enabled);
    let changed = response.clicked();
    if changed {
        *checked = !*checked;
    }
    let s = style();
    let mark = area(rect.min.x, rect.min.y + ((rect.height() - BOX) / 2.0).floor(), BOX, BOX);
    let (fill, line) = match (enabled, *checked) {
        (false, _) => (s.select, s.line),
        (true, true) => (s.accent_bright, s.accent_bright),
        (true, false) => (s.input, s.line),
    };
    super::framed(ui.painter(), mark, fill, line);
    label(ui, rect, caption, enabled);
    tip(ui, &response, hint);
    changed
}

/// Returns whether the user picked it.
pub fn radio(ui: &Ui, rect: Rect, caption: &str, checked: bool, enabled: bool, hint: &str) -> bool {
    let response = interact(ui, rect, caption, enabled);
    let s = style();
    let size = if checked { 17.0 } else { BOX };
    let mark = area(rect.min.x, rect.min.y + ((rect.height() - size) / 2.0).floor(), size, size);
    if checked {
        ui.painter().rect(mark, 7.0, s.accent_bright, Stroke::new(2.0, s.input), StrokeKind::Inside);
    } else {
        ui.painter().rect(mark, 7.0, s.input, Stroke::new(1.0, s.line), StrokeKind::Inside);
    }
    label(ui, rect.translate(vec2(size - BOX, 0.0)), caption, enabled);
    tip(ui, &response, hint);
    response.clicked()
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
    ui.painter().rect_filled(area(rect.min.x, middle - 2.0, rect.width(), 4.0), 0.0, s.line);
    let left = rect.min.x + room * (*value as f32 - low) / (high - low).max(1.0);
    ui.painter().rect_filled(area(left.round(), middle - 6.0, HANDLE, 12.0), 0.0, s.accent);
    *value != before
}
