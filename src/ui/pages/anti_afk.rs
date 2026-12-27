//! Keeps the clients active so Roblox does not disconnect them.

use egui::{Align2, Event, PointerButton, Rect, Ui};

use crate::features::anti_afk::Config;
use crate::platform::keys::Press;
use crate::ui::account_row::SMALL;
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{CheckBox, NumberField, area, button};

const RECORDING: &str = "anti-afk";

pub struct AntiAfkPage {
    pub config: Config,
    /// What the worker wants to show next to the mouse.
    pub countdown: Option<String>,
    preview: bool,
    /// The left mouse button was picked while it was over the button of the key. That was
    /// not a click.
    picked_click: bool,
}

/// Whether the key can be pressed for the user.
fn usable(name: &str) -> bool {
    match name.chars().next() {
        Some(letter) if name.chars().nth(1).is_none() => {
            letter.is_alphanumeric() || "-=[]\\;',./`".contains(letter)
        }
        _ => Press::from_name(name).is_some(),
    }
}

impl AntiAfkPage {
    pub fn new(core: &Core) -> Self {
        Self {
            config: Config::load(&core.settings),
            countdown: None,
            preview: false,
            picked_click: false,
        }
    }

    /// The text next to the mouse and its size in percent.
    pub fn note(&self) -> Option<(&str, u32)> {
        let preview = self.preview.then_some("Anti-AFK Maintenance in 30s");
        self.countdown
            .as_deref()
            .or(preview)
            .map(|text| (text, self.config.note_size))
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (left, width) = (rect.min.x + 10.0, rect.width() - 20.0);
        let line = |top: f32, height: f32| area(left, rect.min.y + top, width, height);
        let painter = ui.painter().clone();
        let before = self.config.clone();

        text::label(
            &painter,
            line(10.0, 17.0),
            Align2::LEFT_CENTER,
            "Anti-AFK",
            Font::bold(13.0),
            s.text,
        );
        let (status, color) = if self.config.enabled {
            ("Status: Running", s.success)
        } else {
            ("Status: Stopped", s.error)
        };
        text::label(
            &painter,
            line(10.0, 17.0),
            Align2::RIGHT_CENTER,
            status,
            SMALL,
            color,
        );
        let about = "Automatically sends key presses to all Roblox windows at set intervals to prevent AFK kicks.";
        let font = Font::regular(10.0);
        let lines = text::wrap(ui.ctx(), about, font, width);
        for (index, words) in lines.iter().enumerate() {
            let place = line(35.0 + index as f32 * 14.0, 14.0);
            text::label(&painter, place, Align2::LEFT_CENTER, words, font, s.muted);
        }
        let more = (lines.len().max(1) - 1) as f32 * 14.0;
        let line = |top: f32, height: f32| line(top + more, height);

        CheckBox::new("Enable Anti-AFK")
            .font(Font::bold(12.0))
            .show(ui, line(57.0, 16.0), &mut self.config.enabled);
        let trigger = button("Trigger Anti-AFK Now")
            .padding(12.0)
            .enabled(before.enabled);
        let size = trigger.width(&painter);
        if trigger
            .show(ui, area(left, line(86.0, 0.0).min.y, size, 36.0))
            .clicked()
        {
            core.anti_afk.trigger();
        }

        let label = |top: f32, height: f32, name: &str| {
            text::label(
                &painter,
                line(top, height),
                Align2::LEFT_CENTER,
                name,
                SMALL,
                s.muted,
            );
            let top = line(top, height).min.y;
            move |width: f32, height: f32| area(left + 88.0, top, width, height)
        };
        let place = label(133.0, 30.0, "Action Key:")(100.0, 30.0).translate(egui::vec2(0.0, 3.0));
        self.key_button(core, ui, place);

        let mut presses = f64::from(self.config.press_count);
        let place = label(173.0, 38.0, "Press Count:")(60.0, 38.0);
        NumberField::new("presses", 1.0..=10.0)
            .boxed(3.0)
            .show(ui, place, &mut presses);
        self.config.press_count = presses as u32;
        let mut minutes = self.config.minutes as f64;
        let place = label(221.0, 38.0, "Interval (min):")(60.0, 38.0);
        NumberField::new("minutes", 1.0..=120.0)
            .boxed(3.0)
            .show(ui, place, &mut minutes);
        self.config.minutes = minutes as u64;

        let countdown = CheckBox::new("Show countdown tooltip").color(s.muted);
        countdown.show(ui, line(269.0, 15.0), &mut self.config.countdown);
        let preview = button(if self.preview {
            "Hide Tooltip"
        } else {
            "Show Tooltip"
        })
        .id("preview")
        .padding(12.0);
        let size = preview.width(&painter);
        if preview
            .show(ui, area(left, line(299.0, 0.0).min.y, size, 36.0))
            .clicked()
        {
            self.preview = !self.preview;
        }
        let mut size = f64::from(self.config.note_size);
        let place = label(340.0, 38.0, "Tooltip Size (%):")(60.0, 38.0);
        NumberField::new("size", 50.0..=200.0)
            .step(10.0)
            .boxed(0.0)
            .show(ui, place, &mut size);
        self.config.note_size = size as u32;

        let worker = Config {
            note_size: before.note_size,
            ..self.config.clone()
        };
        if worker != before {
            core.act(App::change_anti_afk);
        } else if self.config != before {
            core.save_setting("anti_afk_tooltip_size", self.config.note_size);
        }
    }

    fn key_button(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let recording = core.recorder.is_on(RECORDING);
        if recording {
            let pressed = ui.input(|input| {
                input.events.iter().find_map(|event| match event {
                    Event::PointerButton {
                        pos,
                        button,
                        pressed: true,
                        ..
                    } => Some((*pos, *button)),
                    _ => None,
                })
            });
            if let Some((at, button)) = pressed {
                core.recorder.stop(RECORDING);
                if rect.contains(at) {
                    self.picked_click = button == PointerButton::Primary;
                    self.config.key = match button {
                        PointerButton::Primary => "lmb",
                        PointerButton::Secondary => "rmb",
                        PointerButton::Middle => "mmb",
                        PointerButton::Extra1 => "mback",
                        PointerButton::Extra2 => "mfwd",
                    }
                    .into();
                }
            }
        }
        let recording = core.recorder.is_on(RECORDING);
        let name = if recording {
            "...".into()
        } else {
            self.config.key.to_uppercase()
        };
        let key = button(&name)
            .id("key")
            .font(Font::bold(11.0))
            .left()
            .radius(3.0);
        let clicked = key.show(ui, rect).clicked();
        if recording {
            let hint = area(rect.max.x + 8.0, rect.min.y - 3.0, 120.0, rect.height());
            let color = style().note;
            text::label(
                ui.painter(),
                hint,
                Align2::LEFT_CENTER,
                "Click to record",
                Font::regular(10.0),
                color,
            );
        }
        if ui.input(|input| input.pointer.primary_released())
            && std::mem::take(&mut self.picked_click)
        {
            return;
        }
        if clicked {
            core.recorder.start(RECORDING, core.window(), |app, input| {
                if input.pressed && usable(&input.name) {
                    app.pages.anti_afk.config.key = input.name.clone();
                    app.change_anti_afk();
                }
                !input.pressed
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_without_a_use_are_not_taken() {
        for name in [
            "w",
            "ş",
            "ı",
            "5",
            "'",
            "space",
            "f12",
            "altgr",
            "numpadenter",
        ] {
            assert!(usable(name), "{name}");
        }
        for name in ["", "esc", "f13", "+", "€"] {
            assert!(!usable(name), "{name}");
        }
    }
}
