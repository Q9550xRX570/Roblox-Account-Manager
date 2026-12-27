//! Lists with rows of the same height.

use std::collections::BTreeSet;

use egui::{EventFilter, Id, Key, PointerButton, Pos2, Rect, Sense, Ui, vec2};

use super::scroll::{Scroll, clipped, pointer_over};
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

/// Which rows of a list are selected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    rows: BTreeSet<usize>,
    /// The row the arrow keys start from.
    current: Option<usize>,
    anchor: usize,
    /// Ctrl and Shift select several rows.
    several: bool,
    /// The selection follows the mouse.
    sweeping: bool,
}

impl Selection {
    /// One row at a time.
    pub fn single() -> Self {
        Self::default()
    }

    pub fn several() -> Self {
        Self {
            several: true,
            ..Self::default()
        }
    }

    pub fn contains(&self, row: usize) -> bool {
        self.rows.contains(&row)
    }

    pub fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().copied()
    }

    /// The selected row of a list with one.
    pub fn one(&self) -> Option<usize> {
        self.rows.first().copied()
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.current = None;
        self.anchor = 0;
    }

    pub fn select(&mut self, row: usize) {
        self.rows = BTreeSet::from([row]);
        self.current = Some(row);
        self.anchor = row;
    }

    /// Selects exactly these rows.
    pub fn set(&mut self, rows: impl Iterator<Item = usize>) {
        self.rows = rows.collect();
        self.current = self.one();
        self.anchor = self.current.unwrap_or(0);
    }

    fn select_to(&mut self, row: usize) {
        self.rows = (self.anchor.min(row)..=self.anchor.max(row)).collect();
        self.current = Some(row);
    }

    fn toggle(&mut self, row: usize) {
        if !self.rows.remove(&row) {
            self.rows.insert(row);
        }
        self.current = Some(row);
        self.anchor = row;
    }

    /// Forgets rows that do not exist anymore.
    fn limit(&mut self, count: usize) {
        self.rows.retain(|row| *row < count);
        self.current = self.current.filter(|row| *row < count);
        self.anchor = self.anchor.min(count.saturating_sub(1));
    }

    /// Returns the row the keyboard moved to.
    fn keys(&mut self, ui: &Ui, count: usize, page: usize) -> Option<usize> {
        let current = self.current.unwrap_or(0);
        let last = count - 1;
        let (target, shift, all) = ui.input(|input| {
            let steps = [
                (Key::ArrowDown, self.current.map_or(0, |row| row + 1)),
                (Key::ArrowUp, current.saturating_sub(1)),
                (Key::PageDown, current + page),
                (Key::PageUp, current.saturating_sub(page)),
                (Key::Home, 0),
                (Key::End, last),
            ];
            let target = steps
                .iter()
                .find(|(key, _)| input.key_pressed(*key))
                .map(|(_, row)| (*row).min(last));
            (
                target,
                input.modifiers.shift,
                input.modifiers.command && input.key_pressed(Key::A),
            )
        });
        if all && self.several {
            self.rows = (0..count).collect();
        }
        let target = target?;
        if shift && self.several {
            self.select_to(target)
        } else {
            self.select(target)
        }
        Some(target)
    }

    fn mouse(&mut self, ui: &Ui, over: bool, row: Option<usize>) {
        let (pressed, down, modifiers) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.button_pressed(PointerButton::Primary),
                pointer.primary_down(),
                input.modifiers,
            )
        });
        if pressed && over {
            match row {
                Some(row) if self.several && modifiers.command => self.toggle(row),
                Some(row) if self.several && modifiers.shift => self.select_to(row),
                Some(row) => {
                    self.select(row);
                    self.sweeping = true;
                }
                None if self.several && !modifiers.command && !modifiers.shift => self.rows.clear(),
                None => {}
            }
        } else if !down {
            self.sweeping = false;
        } else if self.sweeping
            && let Some(row) = row
            && self.current != Some(row)
        {
            if self.several {
                self.select_to(row)
            } else {
                self.select(row)
            }
        }
    }
}

/// A list whose rows can be selected.
pub struct ListBox<'a> {
    pub height: f32,
    pub count: usize,
    pub selection: &'a mut Selection,
}

/// What the user did with a list.
#[derive(Default)]
pub struct ListClicks {
    /// The row that was clicked with the right button, and where.
    pub menu: Option<(usize, Pos2)>,
    pub double: Option<usize>,
}

impl ListBox<'_> {
    /// Calls `add` with every visible row and whether it is selected.
    pub fn show(
        self,
        ui: &mut Ui,
        salt: &str,
        rect: Rect,
        mut add: impl FnMut(&mut Ui, usize, Rect, bool),
    ) -> ListClicks {
        let Self {
            height,
            count,
            selection,
        } = self;
        let mut clicks = ListClicks::default();
        selection.limit(count);
        let id: Id = ui.scope_id().with(("list", salt));
        let response = ui.interact(rect, id, Sense::click());
        let mut scroll = Scroll::vertical(ui, salt, rect, height * count as f32);
        let origin = scroll.origin();
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let row_at = |at: Pos2| {
            let row = ((at.y - origin.y) / height).floor();
            (row >= 0.0 && (row as usize) < count).then_some(row as usize)
        };
        if let Some(pointer) = pointer {
            let over = pointer_over(ui, scroll.view);
            selection.mouse(ui, over, row_at(pointer));
            if over && ui.input(|input| input.pointer.any_pressed()) {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
        }
        if let Some(row) = response
            .interact_pointer_pos()
            .filter(|at| scroll.view.contains(*at))
            .and_then(row_at)
        {
            if response.secondary_clicked() {
                if !selection.contains(row) {
                    selection.select(row);
                }
                clicks.menu = pointer.map(|pointer| (row, pointer));
            }
            clicks.double = response.double_clicked().then_some(row);
        }
        if count > 0 && ui.memory(|memory| memory.has_focus(id)) {
            let filter = EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
            let page = (scroll.view.height() / height).max(1.0) as usize;
            if let Some(row) = selection.keys(ui, count, page) {
                scroll.reveal(row as f32 * height, height);
            }
        }
        let origin = scroll.origin();
        clipped(ui, salt, scroll.view, |ui| {
            let first = (scroll.offset() / height) as usize;
            let last = ((scroll.offset() + scroll.view.height()) / height).ceil() as usize;
            for row in first..last.min(count) {
                let place = area(
                    origin.x,
                    origin.y + row as f32 * height,
                    scroll.view.width(),
                    height,
                );
                add(ui, row, place, selection.contains(row));
            }
        });
        scroll.finish(ui);
        clicks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_selected_like_in_other_programs() {
        let mut selection = Selection::several();
        let rows = |selection: &Selection| selection.rows().collect::<Vec<_>>();
        selection.select(4);
        selection.select_to(2);
        assert_eq!(
            (rows(&selection), selection.current),
            (vec![2, 3, 4], Some(2))
        );
        selection.select_to(6);
        assert_eq!(rows(&selection), [4, 5, 6]);
        selection.toggle(5);
        selection.toggle(1);
        assert_eq!(rows(&selection), [1, 4, 6]);
        selection.limit(5);
        assert_eq!((rows(&selection), selection.one()), (vec![1, 4], Some(1)));
        selection.limit(0);
        assert_eq!((selection.one(), selection.current), (None, None));
    }
}
