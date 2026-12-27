//! The note next to the mouse that counts down to the next Anti-AFK run.

use egui::{Align2, Stroke, StrokeKind, Ui, Vec2, vec2};

use super::fonts::Font;
use super::style::style;
use super::text;
use super::window::{Placement, WindowKey, WindowSpec};

/// Font and size of the note. `percent` makes it smaller or bigger.
fn layout(ctx: &egui::Context, text: &str, percent: u32) -> (Font, Vec2) {
    let scaled = |size: f32, least: f32| (size * percent as f32 / 100.0).round().max(least);
    let font = Font::bold(scaled(11.0, 8.0));
    let size = vec2(
        text::text_width(ctx, text, font).ceil() + 2.0 * scaled(12.0, 6.0) + 2.0,
        font.line_height() + 2.0 * scaled(5.0, 3.0) + 2.0,
    );
    (font, size)
}

pub fn window(ctx: &egui::Context, text: &str, percent: u32) -> WindowSpec {
    WindowSpec {
        key: WindowKey::MouseNote,
        title: String::new(),
        size: layout(ctx, text, percent).1,
        min_size: None,
        resizable: false,
        framed: false,
        on_top: true,
        visible: true,
        taskbar: false,
        owner: None,
        modal: false,
        passive: true,
        placement: Placement::Mouse,
    }
}

pub fn show(ui: &Ui, text: &str, percent: u32) {
    let s = style();
    let rect = ui.max_rect();
    ui.painter().rect(
        rect,
        4.0,
        s.solid_panel,
        Stroke::new(1.0, s.line),
        StrokeKind::Inside,
    );
    let (font, _) = layout(ui.ctx(), text, percent);
    text::label(
        ui.painter(),
        rect,
        Align2::CENTER_CENTER,
        text,
        font,
        s.text,
    );
}
