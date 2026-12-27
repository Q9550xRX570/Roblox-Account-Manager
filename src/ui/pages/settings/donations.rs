//! A link for people who want to give something back to the author of the original.

use egui::{Align2, Rect, Stroke, StrokeKind, Ui, vec2};

use crate::ui::app::Core;
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Look, area, button};

const LINK: &str = "https://www.roblox.com/games/718090786/donation#!/store";

pub fn show(core: &mut Core, ui: &mut Ui, rect: Rect) {
    let s = style();
    let free = (rect.size() - vec2(242.0, 182.0)) / 2.0;
    let card = Rect::from_min_size(
        rect.min + vec2(free.x.round(), free.y.round()),
        vec2(242.0, 182.0),
    );
    ui.painter().rect(
        card,
        10.0,
        s.panel,
        Stroke::new(1.0, s.line),
        StrokeKind::Inside,
    );
    let line = |top: f32, height: f32| {
        area(
            card.min.x + 33.0,
            card.min.y + top,
            card.width() - 66.0,
            height,
        )
    };
    let label = |rect: Rect, words: &str, font: Font, color| {
        text::label(
            ui.painter(),
            rect,
            Align2::CENTER_CENTER,
            words,
            font,
            color,
        );
    };
    label(
        line(33.0, 20.0),
        "Support the Creator",
        Font::bold(15.0),
        s.text,
    );
    let font = Font::regular(11.0);
    let lines = text::wrap(
        ui.ctx(),
        "Support the creator by donating via Robux!",
        font,
        176.0,
    );
    for (index, words) in lines.iter().enumerate() {
        label(line(71.0 + index as f32 * 15.0, 15.0), words, font, s.muted);
    }

    let slot = ui.scope_id().with("copied");
    let now = ui.input(|input| input.time);
    let copied = ui
        .data(|data| data.get_temp::<f64>(slot))
        .is_some_and(|at| now - at < 2.0);
    let copy = button(if copied { "Copied!" } else { "Copy Link" })
        .id("donation")
        .look(Look::Accent)
        .font(Font::semibold(12.0))
        .left()
        .padding(7.0)
        .radius(6.0)
        .show(ui, line(119.0, 30.0));
    if copy.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if copy.clicked() {
        core.copy(LINK.into());
        ui.data_mut(|data| data.insert_temp(slot, now));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(2));
    }
}
