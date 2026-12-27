//! Lists with rows of the same height.

use egui::{Rect, Ui, vec2};

use super::scroll::{Scroll, clipped};
use super::{area, framed};
use crate::ui::style::style;

/// Paints the frame of a list and returns the area inside of it.
pub fn list_frame(ui: &Ui, rect: Rect) -> Rect {
    let s = style();
    framed(ui.painter(), rect, s.input, s.line);
    rect.shrink(3.0)
}

pub struct Rows {
    pub height: f32,
    pub count: usize,
    /// Scroll to this row.
    pub reveal: Option<usize>,
}

impl Rows {
    /// Calls `add` with every visible row. Hidden rows cost nothing, so lists can be long.
    pub fn show(
        self,
        ui: &mut Ui,
        salt: &str,
        rect: Rect,
        mut add: impl FnMut(&mut Ui, usize, Rect),
    ) {
        let mut scroll = Scroll::vertical(ui, salt, rect, self.height * self.count as f32);
        if let Some(row) = self.reveal {
            scroll.reveal(row as f32 * self.height, self.height);
        }
        let first = (scroll.offset() / self.height) as usize;
        let last = ((scroll.offset() + scroll.view.height()) / self.height).ceil() as usize;
        let origin = scroll.origin();
        clipped(ui, salt, scroll.view, |ui| {
            for row in first..last.min(self.count) {
                let at = origin + vec2(0.0, row as f32 * self.height);
                add(ui, row, area(at.x, at.y, scroll.view.width(), self.height));
            }
        });
        scroll.finish(ui);
    }
}
