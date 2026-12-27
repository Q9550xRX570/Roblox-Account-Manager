//! Rows that can be wider than their place, and the corner that resizes a window.

use egui::{
    Color32, EventFilter, Key, PointerButton, Pos2, Rect, Sense, Ui, Vec2, ViewportCommand, pos2,
    vec2,
};

use super::{area, clipped, framed, pointer_over, tip};
use crate::ui::icons::{self, Icon};
use crate::ui::style::style;

/// A row of controls that is moved sideways with the wheel or the bar below it.
/// `add` gets the top left corner of the row.
pub fn strip(ui: &mut Ui, salt: &str, rect: Rect, size: Vec2, add: impl FnOnce(&mut Ui, Pos2)) {
    let limit = (size.x - rect.width()).max(0.0);
    let slot = ui.scope_id().with(("strip", salt));
    let mut offset = ui
        .data(|data| data.get_temp::<f32>(slot))
        .unwrap_or(0.0)
        .clamp(0.0, limit);
    if limit > 0.0 && pointer_over(ui, rect) {
        offset -= ui.input(|input| {
            let wheel = input.events.iter().filter_map(|event| match event {
                egui::Event::MouseWheel { delta, .. } => Some((delta.x + delta.y) * 40.0),
                _ => None,
            });
            wheel.sum::<f32>()
        });
        offset = offset.clamp(0.0, limit);
    }
    // The bar takes the lower part, without it the row is centered.
    let top = if limit > 0.0 {
        rect.min.y
    } else {
        rect.min.y + (rect.height() - size.y) / 2.0
    };
    clipped(ui, salt, rect, |ui| {
        add(ui, pos2(rect.min.x - offset.round(), top))
    });
    if limit > 0.0 {
        let length = rect.width() * rect.width() / size.x;
        let room = rect.width() - length;
        let bar = area(
            rect.min.x + room * offset / limit,
            top + size.y + 2.0,
            length,
            3.0,
        );
        let response = ui.interact(bar.expand2(vec2(0.0, 4.0)), slot.with("bar"), Sense::drag());
        offset = (offset + response.drag_delta().x / room.max(1.0) * limit).clamp(0.0, limit);
        let color = if response.hovered() || response.dragged() {
            0xB4
        } else {
            0x97
        };
        ui.painter()
            .rect_filled(bar, 1.5, Color32::from_gray(color));
    }
    ui.data_mut(|data| data.insert_temp(slot, offset));
}

/// The corner that changes the size of a window. Returns how much the arrow keys changed it.
pub fn resize_handle(ui: &mut Ui, window: Rect) -> Vec2 {
    let rect = Rect::from_min_max(window.max - vec2(20.0, 20.0), window.max);
    let id = ui.scope_id().with("resize");
    let response = ui.interact(
        rect,
        id,
        Sense::drag().union(Sense::focusable_noninteractive()),
    );
    let s = style();
    if pointer_over(ui, rect) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    if response.drag_started_by(PointerButton::Primary) {
        let corner = egui::viewport::ResizeDirection::SouthEast;
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(corner));
    }
    let mut change = Vec2::ZERO;
    if response.has_focus() {
        let filter = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
        framed(ui.painter(), rect, Color32::TRANSPARENT, s.accent);
        ui.input(|input| {
            for (key, by) in [
                (Key::ArrowRight, vec2(10.0, 0.0)),
                (Key::ArrowLeft, vec2(-10.0, 0.0)),
                (Key::ArrowDown, vec2(0.0, 10.0)),
                (Key::ArrowUp, vec2(0.0, -10.0)),
            ] {
                if input.key_pressed(key) {
                    change += by;
                }
            }
        });
    }
    let color = if response.hovered() { s.text } else { s.muted };
    Icon::Resize.paint(ui.painter(), rect.min + vec2(2.0, 2.0), icons::SIZE, color);
    tip(
        ui,
        &response,
        "Drag to resize. Arrow keys resize when focused.",
    );
    change
}
