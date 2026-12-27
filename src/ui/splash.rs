//! The small window that is shown while the program starts.

use egui::{Align2, Ui, Vec2, pos2, vec2};

use super::fonts::Font;
use super::pictures;
use super::style::style;
use super::text;
use super::widgets::area;
use super::window::{Placement, WindowKey, WindowSpec};
use crate::core::APP_VERSION;

const SIZE: Vec2 = vec2(380.0, 190.0);
/// How long it is there, in seconds.
pub const TIME: f32 = 0.6;
const STEPS: [(&str, f32); 5] = [
    ("Loading settings", 0.35),
    ("Opening your accounts", 0.5),
    ("Building the interface", 0.75),
    ("Finishing setup", 0.9),
    ("Ready", 1.0),
];

#[derive(Default)]
pub struct Splash {
    since: Option<f64>,
}

pub fn window() -> WindowSpec {
    WindowSpec {
        key: WindowKey::Splash,
        title: "Roblox Account Manager".into(),
        size: SIZE,
        min_size: None,
        resizable: false,
        framed: false,
        on_top: true,
        visible: true,
        taskbar: false,
        owner: None,
        modal: false,
        passive: false,
        placement: Placement::ScreenCenter,
    }
}

impl Splash {
    pub fn show(&mut self, ui: &Ui) {
        let now = ui.input(|input| input.time);
        let passed = (now - *self.since.get_or_insert(now)) as f32 / TIME * STEPS.len() as f32;
        let index = (passed as usize).min(STEPS.len() - 1);
        let (status, target) = STEPS[index];
        let before = index.checked_sub(1).map_or(0.2, |index| STEPS[index].1);
        let part = 1.0 - (1.0 - (passed - index as f32).clamp(0.0, 1.0)).powi(3);
        let progress = before + (target - before) * part;

        let (s, painter, rect) = (style(), ui.painter(), ui.max_rect());
        painter.rect(rect, 0.0, s.solid_bg, egui::Stroke::new(1.0, s.line), egui::StrokeKind::Inside);
        if s.modern {
            // The panel of the other windows.
            let panel = rect.shrink(6.0);
            painter.rect(panel, 12.0, s.solid_panel, egui::Stroke::new(1.0, s.line), egui::StrokeKind::Inside);
        }
        let icon = area(rect.min.x + 28.0, rect.min.y + 34.0, 44.0, 44.0);
        pictures::paint(painter, icon, "app", pictures::Shape::Square, pictures::app_icon);
        let line = |left: f32, top: f32, height: f32| {
            egui::Rect::from_min_max(pos2(left, rect.min.y + top), pos2(rect.max.x - 28.0, rect.min.y + top + height))
        };
        let left = rect.min.x + 86.0;
        let side = Align2::LEFT_CENTER;
        text::label(painter, line(left, 36.0, 26.0), side, "Roblox Account Manager", Font::semibold(20.0), s.text);
        let small = Font::regular(12.0);
        text::label(painter, line(left, 63.0, 16.0), side, &format!("Version {APP_VERSION}"), small, s.muted);
        text::label(painter, line(rect.min.x + 28.0, 118.0, 20.0), side, status, small, s.muted);
        let track = line(rect.min.x + 28.0, 150.0, 3.0);
        painter.rect_filled(track, 1.5, s.line);
        painter.rect_filled(area(track.min.x, track.min.y, track.width() * progress, 3.0), 1.5, s.accent);
        ui.ctx().request_repaint();
    }
}
