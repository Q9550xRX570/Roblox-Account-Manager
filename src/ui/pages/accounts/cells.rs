//! Where every account is: below each other in a list, or as cards next to each other.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

use crate::ui::account_row::ROW;
use crate::ui::widgets::area;

const CARD: Vec2 = vec2(216.0, 60.0);
const GAP: f32 = 10.0;

pub struct Cells {
    origin: Pos2,
    pub columns: usize,
    /// Size of one account.
    cell: Vec2,
    gap: f32,
    count: usize,
}

impl Cells {
    pub fn list(width: f32, count: usize) -> Self {
        Self { origin: Pos2::ZERO, columns: 1, cell: vec2(width, ROW), gap: 0.0, count }
    }

    /// As many cards next to each other as there is room for.
    pub fn cards(width: f32, count: usize) -> Self {
        let columns = ((width + GAP) / (CARD.x + GAP)).floor().max(1.0);
        let card = ((width + GAP) / columns - GAP).floor().max(1.0);
        Self { origin: Pos2::ZERO, columns: columns as usize, cell: vec2(card, CARD.y), gap: GAP, count }
    }

    /// Puts the first account at `origin`.
    pub fn at(self, origin: Pos2) -> Self {
        Self { origin, ..self }
    }

    fn step(&self) -> Vec2 {
        self.cell + Vec2::splat(self.gap)
    }

    /// Height of all accounts together.
    pub fn height(&self) -> f32 {
        let rows = self.count.div_ceil(self.columns) as f32;
        (rows * self.step().y - self.gap).max(0.0)
    }

    /// Top and height of the row with an account, without the position of the list.
    pub fn row(&self, index: usize) -> (f32, f32) {
        ((index / self.columns) as f32 * self.step().y, self.cell.y)
    }

    pub fn place(&self, index: usize) -> Rect {
        let column = (index % self.columns) as f32;
        area(self.origin.x + column * self.step().x, self.origin.y + self.row(index).0, self.cell.x, self.cell.y)
    }

    /// The account at a position, or the number of accounts behind the last one.
    pub fn nearest(&self, at: Pos2) -> usize {
        let at = (at - self.origin) / self.step();
        let column = (at.x.floor().max(0.0) as usize).min(self.columns - 1);
        (at.y.floor().max(0.0) as usize * self.columns + column).min(self.count)
    }

    /// The account under the mouse.
    pub fn hit(&self, at: Pos2) -> Option<usize> {
        let index = self.nearest(at);
        (index < self.count && self.place(index).contains(at)).then_some(index)
    }

    /// The accounts a frame touches.
    pub fn inside(&self, frame: Rect) -> impl Iterator<Item = usize> + '_ {
        (0..self.count).filter(move |index| self.place(*index).intersects(frame))
    }

    /// Where something that is dropped goes, and the line that shows it.
    pub fn drop_at(&self, at: Pos2) -> (usize, Rect) {
        let inside = (at - self.origin) / self.step();
        if self.columns == 1 && self.gap == 0.0 {
            let index = (inside.y.round().max(0.0) as usize).min(self.count);
            let more = if index == self.count { 2.0 } else { 1.0 };
            let y = self.origin.y + index as f32 * self.cell.y - more;
            return (index, area(self.origin.x, y, self.cell.x, 2.0));
        }
        let last = self.count.saturating_sub(1) / self.columns;
        let row = (inside.y.floor().max(0.0) as usize).min(last);
        let used = (self.count - (row * self.columns).min(self.count)).min(self.columns);
        let column = (inside.x.round().max(0.0) as usize).min(used);
        let corner = pos2(
            self.origin.x + column as f32 * self.step().x - self.gap / 2.0 - 1.0,
            self.origin.y + row as f32 * self.step().y,
        );
        (row * self.columns + column, area(corner.x, corner.y, 2.0, self.cell.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_has_one_account_in_a_row() {
        let cells = Cells::list(300.0, 3).at(pos2(10.0, 100.0));
        assert_eq!(cells.height(), 3.0 * ROW);
        assert_eq!(cells.place(1), area(10.0, 100.0 + ROW, 300.0, ROW));
        assert_eq!(cells.hit(pos2(200.0, 100.0 + ROW * 2.5)), Some(2));
        assert_eq!(cells.hit(pos2(200.0, 100.0 + ROW * 3.5)), None);
        assert_eq!(cells.nearest(pos2(0.0, 0.0)), 0);
        assert_eq!(cells.nearest(pos2(0.0, 900.0)), 3);
        assert_eq!(cells.drop_at(pos2(0.0, 100.0 + ROW * 1.4)).0, 1);
        assert_eq!(cells.drop_at(pos2(0.0, 100.0 + ROW * 1.6)).0, 2);
        assert_eq!(cells.drop_at(pos2(0.0, 900.0)).0, 3);
    }

    #[test]
    fn cards_fill_the_width() {
        let cells = Cells::cards(700.0, 7).at(pos2(20.0, 50.0));
        assert_eq!(cells.columns, 3);
        let right = cells.place(2).max.x;
        assert!((717.0..=720.0).contains(&right), "{right}");
        assert_eq!(cells.height(), 3.0 * CARD.y + 2.0 * GAP);
        assert_eq!(cells.row(4), (CARD.y + GAP, CARD.y));
        for index in 0..7 {
            assert_eq!(cells.hit(cells.place(index).center()), Some(index));
        }
        // Between two cards and next to the last one is nothing.
        assert_eq!(cells.hit(cells.place(0).right_center() + vec2(GAP / 2.0, 0.0)), None);
        assert_eq!(cells.hit(cells.place(6).center() + vec2(300.0, 0.0)), None);
        assert_eq!(Cells::cards(100.0, 4).columns, 1);
        assert_eq!(Cells::cards(-50.0, 4).columns, 1);
    }

    #[test]
    fn a_frame_takes_what_it_touches() {
        let cells = Cells::cards(700.0, 7).at(pos2(20.0, 50.0));
        let frame = |from: Pos2, to: Pos2| cells.inside(Rect::from_two_pos(from, to)).collect::<Vec<_>>();
        // From the room below the last card up to the middle of the second row.
        assert_eq!(frame(pos2(400.0, 400.0), cells.place(3).center()), [3, 4, 6]);
        assert!(frame(pos2(500.0, 400.0), cells.place(6).right_center() + vec2(3.0, 0.0)).is_empty());
        let list = Cells::list(300.0, 5);
        let taken = Rect::from_two_pos(pos2(50.0, ROW * 1.5), pos2(60.0, ROW * 3.5));
        assert_eq!(list.inside(taken).collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn cards_are_dropped_between_others() {
        let cells = Cells::cards(700.0, 7).at(pos2(20.0, 50.0));
        let left = |index: usize| cells.place(index).left_center();
        assert_eq!(cells.drop_at(left(0)).0, 0);
        assert_eq!(cells.drop_at(left(4) + vec2(5.0, 0.0)).0, 4);
        // Behind the last one of a row and of all.
        let (index, line) = cells.drop_at(cells.place(2).right_center());
        assert_eq!(index, 3);
        assert!(line.min.x > cells.place(2).max.x && line.center().y == cells.place(2).center().y);
        assert_eq!(cells.drop_at(pos2(700.0, 900.0)).0, 7);
        assert_eq!(Cells::cards(700.0, 0).drop_at(pos2(50.0, 50.0)).0, 0);
    }
}
