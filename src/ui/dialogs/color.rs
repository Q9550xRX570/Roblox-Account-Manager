//! Picks a color.

use egui::{
    Align2, Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use serde_json::Value;

use super::{ButtonRow, Dialog};
use crate::platform::screen::ColorPick;
use crate::theme::Rgb;
use crate::ui::app::{App, Core};
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{FIELD_FONT, Field, NumberField, area, button, framed};

/// The setting with the user's own colors.
const CUSTOM: &str = "custom_picker_colors";
const FIELD: Rect = Rect {
    min: pos2(248.0, 21.0),
    max: pos2(468.0, 221.0),
};
const STRIP: Rect = Rect {
    min: pos2(485.0, 20.0),
    max: pos2(500.0, 222.0),
};

/// Hue 0 to 359, saturation and value 0 to 255.
type Hsv = [f64; 3];

fn to_hsv(Rgb(r, g, b): Rgb) -> Hsv {
    let [r, g, b] = [r, g, b].map(f64::from);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let range = high - low;
    let hue = if range == 0.0 {
        0.0
    } else if high == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if high == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    let saturation = if high == 0.0 {
        0.0
    } else {
        range / high * 255.0
    };
    [(hue * 60.0).round() % 360.0, saturation.round(), high]
}

fn to_rgb([hue, saturation, value]: Hsv) -> Rgb {
    let part = |offset: f64| {
        let position = (offset + hue / 60.0).rem_euclid(6.0);
        let darker = position.min(4.0 - position).clamp(0.0, 1.0);
        (value * (1.0 - saturation / 255.0 * darker)).round() as u8
    };
    Rgb(part(5.0), part(3.0), part(1.0))
}

/// The 48 colors on the left, column by column.
fn basic(index: usize) -> Rgb {
    let part = |step: usize, steps: usize| (step * 255 / steps) as u8;
    Rgb(
        part(index / 3 % 4, 3),
        part(index / 12, 3),
        part(index % 3, 2),
    )
}

pub struct ColorPicker {
    title: String,
    color: Rgb,
    hsv: Hsv,
    html: String,
    custom: Option<[Rgb; 16]>,
    /// Where the next own color goes.
    next: usize,
    pick: Option<ColorPick>,
    before_pick: Rgb,
    done: Option<Box<dyn FnOnce(&mut App, Rgb)>>,
}

impl ColorPicker {
    pub fn new(title: &str, color: Rgb, done: impl FnOnce(&mut App, Rgb) + 'static) -> Self {
        let mut picker = Self {
            title: title.to_owned(),
            color,
            hsv: [0.0; 3],
            html: String::new(),
            custom: None,
            next: 0,
            pick: None,
            before_pick: color,
            done: Some(Box::new(done)),
        };
        picker.set(color);
        picker
    }

    fn set(&mut self, color: Rgb) {
        let hue = self.hsv[0];
        self.color = color;
        self.hsv = to_hsv(color);
        if self.hsv[1] == 0.0 {
            // Gray has no hue of its own.
            self.hsv[0] = hue;
        }
        self.html = color.to_string().to_lowercase();
    }

    fn set_hsv(&mut self, hsv: Hsv) {
        self.color = to_rgb(hsv);
        self.hsv = hsv;
        self.html = self.color.to_string().to_lowercase();
    }

    /// Follows the mouse over the whole screen until it is clicked.
    fn follow_mouse(&mut self, ui: &Ui) {
        let Some(pick) = &self.pick else { return };
        if let Some((at, [r, g, b])) = pick.under_mouse() {
            let is_done = pick.is_done();
            self.set(Rgb(r, g, b));
            let words = format!("Cursor at {}, {}\nPress ESC to cancel", at[0], at[1]);
            let lines: Vec<String> = words.lines().map(str::to_owned).collect();
            super::paint_lines(ui, 11.0, 222.0, &lines, FIELD_FONT, style().text);
            if is_done {
                self.pick = None;
            }
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
    }

    fn swatches(
        &mut self,
        ui: &mut Ui,
        corner: Pos2,
        count: usize,
        color_at: impl Fn(usize) -> Rgb,
    ) -> Option<usize> {
        let rows = count / 8;
        let mut clicked = None;
        for index in 0..count {
            let (column, row) = (index / rows, index % rows);
            let cell = area(
                corner.x + column as f32 * 28.0,
                corner.y + row as f32 * 24.0,
                28.0,
                24.0,
            );
            let color = color_at(index);
            ui.painter().rect_filled(
                area(cell.min.x + 5.0, cell.min.y + 5.0, 18.0, 14.0),
                0.0,
                Color32::from(color),
            );
            let response = ui.interact(
                cell,
                ui.scope_id().with(("swatch", count, index)),
                Sense::click(),
            );
            if response.has_focus() {
                ui.painter().rect_stroke(
                    cell.shrink(1.5),
                    3.0,
                    Stroke::new(1.0, style().text),
                    StrokeKind::Inside,
                );
            }
            if response.clicked() {
                self.set(color);
                response.request_focus();
                clicked = Some(index);
            }
        }
        clicked
    }

    fn field(&mut self, ui: &mut Ui) {
        let mut mesh = Mesh::default();
        for column in 0..=6 {
            for (y, saturation) in [(FIELD.min.y, 255.0), (FIELD.max.y, 0.0)] {
                let x = FIELD.min.x + FIELD.width() * column as f32 / 6.0;
                let color = to_rgb([360.0 - f64::from(column) * 60.0, saturation, 200.0]);
                mesh.colored_vertex(pos2(x, y), color.into());
            }
        }
        for column in 0..6 {
            let first = column * 2;
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first + 1, first + 2, first + 3);
        }
        ui.painter().add(Shape::mesh(mesh));
        let response = ui.interact(FIELD, ui.scope_id().with("field"), Sense::click_and_drag());
        if let Some(at) = response.interact_pointer_pos() {
            let part = ((at - FIELD.min) / FIELD.size()).clamp(Vec2::ZERO, Vec2::splat(1.0));
            let hue = (359.0 * f64::from(1.0 - part.x)).round();
            self.set_hsv([hue, (255.0 * f64::from(1.0 - part.y)).round(), self.hsv[2]]);
        }
        let part = vec2(
            1.0 - self.hsv[0] as f32 / 359.0,
            1.0 - self.hsv[1] as f32 / 255.0,
        );
        let at = (FIELD.min + part * FIELD.size()).round();
        let painter = ui.painter().with_clip_rect(FIELD);
        painter.rect_filled(area(at.x - 9.0, at.y, 20.0, 2.0), 0.0, Color32::BLACK);
        painter.rect_filled(area(at.x, at.y - 9.0, 2.0, 20.0), 0.0, Color32::BLACK);
    }

    fn strip(&mut self, ui: &mut Ui) {
        let mut mesh = Mesh::default();
        let inside = STRIP.shrink(1.0);
        framed(ui.painter(), STRIP, Color32::BLACK, style().line);
        for (y, value) in [(inside.min.y, 255.0), (inside.max.y, 0.0)] {
            let color = to_rgb([self.hsv[0], self.hsv[1], value]);
            mesh.colored_vertex(pos2(inside.min.x, y), color.into());
            mesh.colored_vertex(pos2(inside.max.x, y), color.into());
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        ui.painter().add(Shape::mesh(mesh));
        let room = area(STRIP.min.x, STRIP.min.y - 3.0, 20.0, 208.0);
        let response = ui.interact(room, ui.scope_id().with("strip"), Sense::click_and_drag());
        if let Some(at) = response.interact_pointer_pos() {
            let part = ((at.y - inside.min.y) / inside.height()).clamp(0.0, 1.0);
            self.set_hsv([
                self.hsv[0],
                self.hsv[1],
                (255.0 * f64::from(1.0 - part)).round(),
            ]);
        }
        let y = inside.min.y + inside.height() * (1.0 - self.hsv[2] as f32 / 255.0);
        let points = [vec2(0.0, 0.0), vec2(5.0, -5.0), vec2(5.0, 5.0)]
            .map(|offset| pos2(STRIP.max.x, y) + offset);
        ui.painter().add(Shape::convex_polygon(
            points.to_vec(),
            style().text,
            Stroke::NONE,
        ));
    }

    fn numbers(&mut self, ui: &mut Ui) {
        let color = style().text;
        let caption = |ui: &Ui, right: f32, top: f32, height: f32, words: &str| {
            let place = Rect::from_min_max(pos2(right - 60.0, top), pos2(right, top + height));
            text::label(
                ui.painter(),
                place,
                Align2::RIGHT_CENTER,
                words,
                FIELD_FONT,
                color,
            );
        };
        for (index, name) in ["Hue:", "Sat:", "Val:"].into_iter().enumerate() {
            let top = 243.0 + index as f32 * 34.0;
            caption(ui, 349.0, top, 28.0, name);
            let mut hsv = self.hsv;
            let field = NumberField::new(name, 0.0..=if index == 0 { 359.0 } else { 255.0 })
                .arrows()
                .underlined();
            if field.show(ui, area(355.0, top, 71.0, 28.0), &mut hsv[index]) {
                self.set_hsv(hsv);
            }
        }
        for (index, name) in ["Red:", "Green:", "Blue:"].into_iter().enumerate() {
            let top = 243.0 + index as f32 * 34.0;
            caption(ui, 469.0, top, 28.0, name);
            let mut parts = [self.color.0, self.color.1, self.color.2].map(f64::from);
            let field = NumberField::new(name, 0.0..=255.0).arrows().underlined();
            if field.show(ui, area(475.0, top, 71.0, 28.0), &mut parts[index]) {
                let [r, g, b] = parts.map(|part| part as u8);
                self.set(Rgb(r, g, b));
            }
        }
        caption(ui, 349.0, 351.0, 34.0, "HTML:");
        let field = Field::new("html", &mut self.html).hollow().limit(7);
        if field.show(ui, area(355.0, 351.0, 120.0, 34.0)).changed()
            && let Some(color) = Rgb::parse(&self.html)
        {
            let html = self.html.clone();
            self.set(color);
            self.html = html;
        }
    }
}

fn saved_colors(core: &Core) -> [Rgb; 16] {
    let saved = core.settings.get(CUSTOM);
    std::array::from_fn(|index| {
        let color = saved.as_ref().and_then(|list| list.get(index)?.as_str());
        color.and_then(Rgb::parse).unwrap_or(Rgb::WHITE)
    })
}

impl Dialog for ColorPicker {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        vec2(563.0, 440.0)
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let words = |ui: &Ui, top: f32, words: &str| {
            text::label(
                ui.painter(),
                area(11.0, top, 224.0, 17.0),
                Align2::LEFT_CENTER,
                words,
                FIELD_FONT,
                style().text,
            );
        };
        words(ui, 11.0, "Basic colors");
        self.swatches(ui, pos2(11.0, 34.0), 48, basic);
        let pick = button("Pick Screen Color")
            .left()
            .enabled(ColorPick::is_possible() && self.pick.is_none());
        if pick.show(ui, area(11.0, 184.0, 224.0, 32.0)).clicked() {
            self.before_pick = self.color;
            self.pick = ColorPick::start();
        }
        self.follow_mouse(ui);
        words(ui, 276.0, "Custom colors");
        let mut custom = *self.custom.get_or_insert_with(|| saved_colors(core));
        if let Some(index) = self.swatches(ui, pos2(11.0, 299.0), 16, |index| custom[index]) {
            self.next = index;
        }
        if button("Add to Custom Colors")
            .left()
            .show(ui, area(11.0, 353.0, 224.0, 32.0))
            .clicked()
        {
            custom[self.next] = self.color;
            self.next = (self.next + 1) % custom.len();
            self.custom = Some(custom);
            core.save_setting(CUSTOM, custom.iter().map(Rgb::to_string).collect::<Value>());
        }
        self.field(ui);
        self.strip(ui);
        ui.painter().rect_filled(
            area(248.0, 244.0, 58.0, 140.0),
            0.0,
            Color32::from(self.color),
        );
        self.numbers(ui);
        match ButtonRow::compact(&["OK", "Cancel"]).show(ui, 552.0, 397.0) {
            Some(0) => {
                if let Some(done) = self.done.take() {
                    let color = self.color;
                    core.act(move |app| done(app, color));
                }
                false
            }
            Some(_) => false,
            None => true,
        }
    }

    fn dismiss(&mut self, _core: &mut Core) -> bool {
        if self.pick.take().is_some() {
            self.set(self.before_pick);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_way_to_hsv_and_back() {
        for index in 0..48 {
            assert_eq!(to_rgb(to_hsv(basic(index))), basic(index));
        }
        assert_eq!(to_hsv(Rgb(0xFA, 0x45, 0x70)), [346.0, 185.0, 250.0]);
        assert_eq!(basic(6), Rgb(170, 0, 0));
        assert_eq!(basic(47), Rgb::WHITE);
    }
}
