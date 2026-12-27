//! The controls of the interface. They are placed at exact positions and look like the
//! ones of the original.

mod button;
mod choice;
mod field;
mod list;
mod log;
pub mod motion;
mod popup;
mod scroll;
mod strip;

pub use button::{Button, Look, SplitButton, button};
pub use choice::{CheckBox, check_box, radio, radio_row, slider};
pub use field::{FIELD_FONT, Field, NumberField, TextArea};
pub use list::{ListBox, Rows, Selection, list_frame};
pub use log::LogView;
pub use popup::{Menu, MenuEntry, MenuResult, OpenMenu, combo, combo_field, tip};
pub use scroll::{SCROLL_BAR, Scroll, clipped, pointer_over};
pub use strip::{resize_handle, strip};

use egui::{Color32, Id, Painter, Rect, Stroke, StrokeKind, pos2, vec2};

/// A rectangle from position and size.
pub fn area(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(width, height))
}

/// Divides `room` equally. What needs more than its part gets it from the others.
pub fn share(needs: &[f32], room: f32) -> Vec<f32> {
    let mut widths = vec![None; needs.len()];
    loop {
        let taken: f32 = widths.iter().flatten().sum();
        let open = widths.iter().filter(|width| width.is_none()).count();
        let part = ((room - taken) / open.max(1) as f32).max(0.0);
        let bigger =
            (0..needs.len()).find(|index| widths[*index].is_none() && needs[*index] > part);
        match bigger {
            Some(index) => widths[index] = Some(needs[index]),
            None => {
                return widths
                    .into_iter()
                    .map(|width| width.unwrap_or(part))
                    .collect();
            }
        }
    }
}

/// Filled area with a one pixel border on the inside.
pub fn framed(painter: &Painter, rect: Rect, fill: Color32, line: Color32) {
    painter.rect(rect, 0.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
}

/// Asks the window to feed an event to the interface, as if the user caused it.
pub fn inject(ctx: &egui::Context, event: egui::Event) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Vec<egui::Event>>(Id::unique("injected"))
            .push(event);
    });
    ctx.request_repaint();
}

pub fn take_injected(ctx: &egui::Context) -> Vec<egui::Event> {
    ctx.data_mut(|data| data.remove_temp(Id::unique("injected")))
        .unwrap_or_default()
}
