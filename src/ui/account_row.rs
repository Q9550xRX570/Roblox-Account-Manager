//! Rows that show an account, several lists have them.

use std::cell::Cell;
use std::rc::Rc;

use egui::{Align2, Color32, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::app::Core;
use super::fonts::{Font, Weight};
use super::pictures;
use super::style::{Style, style};
use super::text;
use super::widgets::{area, tip};

pub const ROW: f32 = 28.0;
pub const SMALL: Font = Font::regular(11.0);
const AVATAR: f32 = 22.0;

/// Puts texts next to each other, behind the picture of the account.
pub struct AccountRow {
    painter: Painter,
    rect: Rect,
    pub avatar: Rect,
    flagged: bool,
    x: Cell<f32>,
    pub style: Rc<Style>,
}

impl AccountRow {
    /// Accounts with a bad cookie are `flagged`.
    pub fn new(
        core: &Core,
        ui: &Ui,
        rect: Rect,
        user_id: &str,
        selected: bool,
        flagged: bool,
    ) -> Self {
        let s = style();
        if selected {
            ui.painter().rect_filled(rect, 0.0, s.select);
        }
        let painter = ui
            .painter()
            .with_clip_rect(ui.painter().clip_rect().intersect(rect));
        let avatar = area(rect.min.x + 10.0, rect.min.y + 3.0, AVATAR, AVATAR);
        let row = Self {
            painter,
            rect,
            avatar,
            flagged,
            x: Cell::new(avatar.max.x + 6.0),
            style: s,
        };
        // Flagged rows are tinted, a little more behind their contents.
        row.tint(Rect::from_min_max(
            pos2(rect.min.x + 6.0, rect.min.y),
            rect.max,
        ));
        row.tint(avatar);
        row.tint(avatar);
        paint_avatar(core, &row.painter, avatar, user_id);
        if flagged {
            row.dot(avatar.min, row.style.warning);
        }
        row
    }

    fn tint(&self, area: Rect) {
        if self.flagged {
            self.painter
                .rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(200, 50, 50, 15));
        }
    }

    /// A small light at the picture.
    pub fn dot(&self, corner: Pos2, color: Color32) {
        let painter = self
            .painter
            .with_clip_rect(self.painter.clip_rect().intersect(self.avatar));
        painter.circle_filled(corner + vec2(4.0, 4.0), 4.0, self.style.solid_bg);
        painter.circle_filled(corner + vec2(4.0, 4.0), 3.0, color);
    }

    /// Room for something `width` wide.
    pub fn reserve(&self, width: f32, gap: f32) -> Rect {
        let place = area(self.x.get(), self.rect.min.y, width, self.rect.height());
        self.x.set(place.max.x + gap);
        place
    }

    /// Adds a text and keeps `gap` free behind it.
    pub fn put(&self, label: &str, font: Font, color: Color32, gap: f32) -> Rect {
        let place = self.reserve(text::width(&self.painter, label, font).ceil(), gap);
        let right = (self.rect.max.x - 6.0).max(place.min.x);
        let place = Rect::from_min_max(place.min, pos2(place.max.x.min(right), place.max.y));
        self.tint(place);
        let clip = self
            .painter
            .clip_rect()
            .intersect(place.expand2(vec2(1.0, 0.0)));
        text::label(
            &self.painter.with_clip_rect(clip),
            place,
            Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
        place
    }

    pub fn line(&self, gap: f32) {
        self.put("|", SMALL, self.style.muted, gap);
    }

    pub fn name(&self, name: &str) -> Rect {
        if self.flagged {
            self.put(
                name,
                Font {
                    weight: Weight::Italic,
                    size: 11.0,
                },
                self.style.warning,
                6.0,
            )
        } else {
            self.put(name, SMALL, self.style.text, 6.0)
        }
    }

    pub fn note(&self, note: &str) {
        if !note.is_empty() {
            self.line(6.0);
            self.put(note, Font::semibold(11.0), self.style.note, 6.0);
        }
    }

    /// A text at the right end.
    pub fn end(&self, label: &str, font: Font, color: Color32) -> Rect {
        let right = self.rect.max.x - 6.0;
        let left = (right - text::width(&self.painter, label, font).ceil()).max(self.x.get());
        let place = Rect::from_min_max(pos2(left, self.rect.min.y), pos2(right, self.rect.max.y));
        text::elided(
            &self.painter,
            place,
            Align2::RIGHT_CENTER,
            label,
            font,
            color,
            text::Elide::Right,
        );
        place
    }

    /// Explains a part of the row.
    pub fn explain(&self, ui: &Ui, place: Rect, salt: &str, lines: &str) {
        let id = ui.scope_id().with(("explain", salt, place.min.x.to_bits()));
        tip(ui, &ui.interact(place, id, Sense::hover()), lines);
    }

    pub fn painter(&self) -> &Painter {
        &self.painter
    }
}

pub fn paint_avatar(core: &Core, painter: &Painter, rect: Rect, user_id: &str) {
    let load = || pictures::decode(&core.avatars.read(user_id)?);
    let key = ("avatar", user_id, core.avatars.version(user_id));
    if user_id.is_empty() || !pictures::paint(painter, rect, key, pictures::Shape::Circle, load) {
        painter.circle_filled(rect.center(), rect.width() / 2.0, style().select);
    }
}
