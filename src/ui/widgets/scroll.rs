//! Areas that show a part of something longer.

use egui::{AsIdSalt, Color32, Id, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::area;
use super::motion::{Motion, animate, motion};

/// Width reserved for the scroll bar.
pub const SCROLL_BAR: f32 = 12.0;

const REST: Color32 = Color32::from_rgb(0x97, 0x97, 0x97);
const ACTIVE: Color32 = Color32::from_rgb(0xB4, 0xB4, 0xB4);

/// Where a scroll area currently is. Kept by the interface under its ID.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    offset: f32,
    /// Position the wheel is moving to.
    target: Option<f32>,
}

pub struct Scroll {
    id: Id,
    /// The visible part, without the scroll bar.
    pub view: Rect,
    bar: Rect,
    length: f32,
    state: State,
    /// Wheel ticks scroll by this much.
    step: f32,
}

impl Scroll {
    /// `rect` is the whole area. The bar only takes its room when it is needed.
    pub fn vertical(ui: &Ui, salt: impl AsIdSalt, rect: Rect, length: f32) -> Self {
        let id = ui.scope_id().with(("scroll", salt));
        let needed = length > rect.height() + 0.5;
        let split = if needed {
            rect.max.x - SCROLL_BAR
        } else {
            rect.max.x
        };
        let mut state = ui
            .data(|data| data.get_temp::<State>(id))
            .unwrap_or_default();
        state.offset = state.offset.clamp(0.0, (length - rect.height()).max(0.0));
        Self {
            id,
            view: Rect::from_min_max(rect.min, pos2(split, rect.max.y)),
            bar: Rect::from_min_max(pos2(split, rect.min.y), rect.max),
            length,
            state,
            step: 48.0,
        }
    }

    pub fn offset(&self) -> f32 {
        self.state.offset
    }

    fn limit(&self) -> f32 {
        (self.length - self.view.height()).max(0.0)
    }

    /// Position of the content's top left corner.
    pub fn origin(&self) -> Pos2 {
        pos2(self.view.min.x, self.view.min.y - self.state.offset.round())
    }

    /// Whether something at this height of the content can be seen.
    pub fn shows(&self, top: f32, height: f32) -> bool {
        top + height > self.state.offset && top < self.state.offset + self.view.height()
    }

    /// Scrolls just far enough to show a part of the content.
    pub fn reveal(&mut self, top: f32, height: f32) {
        let end = top + height - self.view.height();
        self.state.offset = self.state.offset.max(end).min(top).clamp(0.0, self.limit());
        self.state.target = None;
    }

    pub fn to_end(&mut self) {
        self.state.offset = self.limit();
        self.state.target = None;
    }

    pub fn move_by(&mut self, distance: f32) {
        self.state.offset = (self.state.offset + distance).clamp(0.0, self.limit());
        self.state.target = None;
    }

    pub fn at_end(&self) -> bool {
        self.state.offset >= self.limit() - 1.0
    }

    /// Handles the wheel and the bar and paints the bar. Call after the contents were
    /// added, their controls take the wheel first.
    pub fn finish(mut self, ui: &Ui) {
        let limit = self.limit();
        if limit > 0.0 {
            let whole = self.view.union(self.bar);
            self.wheel(ui, whole);
            self.drag_bar(ui);
        }
        self.state.offset = self.state.offset.clamp(0.0, limit);
        ui.data_mut(|data| data.insert_temp(self.id, self.state));
    }

    fn wheel(&mut self, ui: &Ui, whole: Rect) {
        if pointer_over(ui, whole) {
            let ticks = |event: &egui::Event| match event {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if !modifiers.ctrl => Some(match unit {
                    egui::MouseWheelUnit::Point => delta.y / 48.0,
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * 8.0,
                }),
                _ => None,
            };
            let from = self.state.target.unwrap_or(self.state.offset);
            let distance: f32 = ui.input(|input| input.events.iter().filter_map(ticks).sum());
            let target = (from - distance * self.step).clamp(0.0, self.limit());
            // At the end the wheel moves the area around this one.
            if target != from {
                self.state.target = Some(target);
                ui.input_mut(|input| input.events.retain(|event| ticks(event).is_none()));
            }
        }
        if let Some(target) = self.state.target {
            let target = target.clamp(0.0, self.limit());
            let rest = target - self.state.offset;
            if rest.abs() < 0.5 || motion(ui.ctx()) != Motion::Full {
                self.state.offset = target;
                self.state.target = None;
            } else {
                let time = ui.input(|input| input.stable_dt.min(0.05));
                self.state.offset += rest * (1.0 - (-time * 22.0).exp());
            }
            ui.ctx().request_repaint();
        }
    }

    fn drag_bar(&mut self, ui: &Ui) {
        let track = self.bar.shrink2(vec2(0.0, 2.0));
        let response = ui.interact(self.bar, self.id.with("bar"), Sense::click_and_drag());
        let size = (track.height() * self.view.height() / self.length).clamp(18.0, track.height());
        let room = (track.height() - size).max(1.0);
        let limit = self.limit();
        let top = |offset: f32| track.min.y + room * offset / limit;
        let grab = self.id.with("grab");
        if response.is_pointer_button_down_on()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let current = top(self.state.offset);
            let held = ui
                .data(|data| data.get_temp::<f32>(grab))
                .unwrap_or_else(|| {
                    // Pressed next to the handle: put its middle under the mouse.
                    let inside = (current..current + size).contains(&pointer.y);
                    if inside {
                        pointer.y - current
                    } else {
                        size / 2.0
                    }
                });
            ui.data_mut(|data| data.insert_temp(grab, held));
            self.state.offset = ((pointer.y - held - track.min.y) / room * limit).clamp(0.0, limit);
            self.state.target = None;
        } else {
            ui.data_mut(|data| data.remove_temp::<f32>(grab));
        }
        let active = response.hovered() || response.is_pointer_button_down_on();
        let wide = animate(
            ui,
            self.id.with("wide"),
            if active { 1.0 } else { 0.0 },
            0.12,
        );
        let width = 2.4 + 3.6 * wide;
        let handle = area(
            self.bar.max.x - 2.6 - width,
            top(self.state.offset),
            width,
            size,
        );
        ui.painter()
            .rect_filled(handle, width / 2.0, if active { ACTIVE } else { REST });
    }
}

/// Whether the mouse is over an area and nothing is in front of it.
pub fn pointer_over(ui: &Ui, rect: Rect) -> bool {
    let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) else {
        return false;
    };
    rect.intersect(ui.clip_rect()).contains(pointer)
        && ui
            .ctx()
            .layer_id_at(pointer)
            .is_none_or(|layer| layer == ui.layer_id())
}

/// Runs `add` with everything outside of `rect` cut off.
pub fn clipped<R>(
    ui: &mut Ui,
    salt: impl AsIdSalt,
    rect: Rect,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .scope_id(ui.scope_id().with(("clip", Id::unique(salt))));
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui)
    })
    .inner
}
