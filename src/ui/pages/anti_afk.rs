//! Keeps the clients active so Roblox does not disconnect them.

use egui::{Align2, Event, PointerButton, Rect, Ui};

use crate::features::anti_afk::Config;
use crate::platform::keys::Press;
use crate::ui::account_row::SMALL;
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::pages::form::{self, Form};
use crate::ui::pages::heading;
use crate::ui::pages::modern::{self, FromRight};
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{CheckBox, NumberField, area, button};

const RECORDING: &str = "anti-afk";
const ABOUT: &str = "Automatically sends key presses to all Roblox windows at set intervals to prevent AFK kicks.";

const ONLY: &str = "Only for Chosen Accounts";
const ONLY_HINT: &str = "The key is only pressed in the games of the accounts you choose, so the one you play with is not disturbed.";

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
        Some(letter) if name.chars().nth(1).is_none() => letter.is_alphanumeric() || "-=[]\\;',./`".contains(letter),
        _ => Press::from_name(name).is_some(),
    }
}

impl AntiAfkPage {
    pub fn new(core: &Core) -> Self {
        Self { config: Config::load(&core.settings), countdown: None, preview: false, picked_click: false }
    }

    /// The text next to the mouse and its size in percent.
    pub fn note(&self) -> Option<(&str, u32)> {
        let preview = self.preview.then_some("Anti-AFK Maintenance in 30s");
        self.countdown.as_deref().or(preview).map(|text| (text, self.config.note_size))
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let before = self.config.clone();
        if style().modern {
            self.cards(core, ui, rect);
        } else {
            self.fields(core, ui, rect);
        }
        let worker = Config { note_size: before.note_size, ..self.config.clone() };
        if worker != before {
            core.act(App::change_anti_afk);
        } else if self.config != before {
            core.save_setting("anti_afk_tooltip_size", self.config.note_size);
        }
    }

    /// The modern interface.
    fn cards(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let was_enabled = self.config.enabled;
        let (status, color) = if was_enabled { ("Running", s.success) } else { ("Stopped", s.error) };
        modern::state(ui.painter(), FromRight::head(ui, rect).rest(), status, color);
        let body = modern::about(ui, rect, ABOUT);

        modern::show_form(core, ui, body, |form| {
            form.section("ANTI-AFK");
            if let Some(on) = form.check_box("Enable Anti-AFK", self.config.enabled, true, "") {
                self.config.enabled = on;
            }
            if form.wide_button("Trigger Anti-AFK Now", |button| button.enabled(was_enabled)).clicked() {
                form.core.anti_afk.trigger();
            }

            form.section("ACTION");
            let place = form.value_row("Action Key", "The key or mouse button that is pressed.", 100.0, 0.0);
            if self.key_button(form.core, form.ui, place) {
                let hint = place.translate(egui::vec2(-108.0, 0.0));
                let font = Font::regular(10.0);
                text::label(form.ui.painter(), hint, Align2::RIGHT_CENTER, "Click to record", font, s.note);
            }
            let number = |form: &mut Form, caption, hint, field: NumberField, value: f64| {
                let place = form.value_row(caption, hint, 100.0, 0.0);
                let mut value = value;
                field.font(form::font()).show(form.ui, place, &mut value);
                value
            };
            let field = NumberField::new("presses", 1.0..=10.0);
            let hint = "How often the key is pressed each time.";
            self.config.press_count = number(form, "Press Count", hint, field, self.config.press_count.into()) as u32;
            let field = NumberField::new("minutes", 1.0..=120.0).suffix(" min");
            let hint = "Roblox disconnects after 20 minutes without input.";
            self.config.minutes = number(form, "Interval", hint, field, self.config.minutes as f64) as u64;

            form.section("ACCOUNTS");
            if let Some(on) = form.check_box(ONLY, self.config.only_chosen, true, ONLY_HINT) {
                self.set_only_chosen(form.core, on);
            }
            let caption = self.choose_caption();
            if form.wide_button(&caption, |button| button.id("choose accounts")).clicked() {
                form.core.act(App::ask_for_anti_afk_accounts);
            }

            form.section("TOOLTIP");
            let hint = "Announces the key presses next to the mouse.";
            if let Some(on) = form.check_box("Show countdown tooltip", self.config.countdown, true, hint) {
                self.config.countdown = on;
            }
            let field = NumberField::new("size", 50.0..=200.0).step(10.0).suffix(" %");
            self.config.note_size = number(form, "Tooltip Size", "", field, self.config.note_size.into()) as u32;
            let caption = if self.preview { "Hide Tooltip" } else { "Show Tooltip" };
            if form.wide_button(caption, |button| button.id("preview")).clicked() {
                self.preview = !self.preview;
            }
        });
    }

    /// The classic interface.
    fn fields(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (left, width) = (rect.min.x + 10.0, rect.width() - 20.0);
        let line = |top: f32, height: f32| area(left, rect.min.y + top, width, height);
        let painter = ui.painter().clone();
        let was_enabled = self.config.enabled;

        heading(ui, line(10.0, 17.0), "Anti-AFK");
        let (status, color) =
            if self.config.enabled { ("Status: Running", s.success) } else { ("Status: Stopped", s.error) };
        text::label(&painter, line(10.0, 17.0), Align2::RIGHT_CENTER, status, SMALL, color);
        let font = Font::regular(10.0);
        let lines = text::wrap(ui.ctx(), ABOUT, font, width);
        for (index, words) in lines.iter().enumerate() {
            let place = line(35.0 + index as f32 * 14.0, 14.0);
            text::label(&painter, place, Align2::LEFT_CENTER, words, font, s.muted);
        }
        let more = (lines.len().max(1) - 1) as f32 * 14.0;
        let line = |top: f32, height: f32| line(top + more, height);

        CheckBox::new("Enable Anti-AFK").font(Font::bold(12.0)).show(ui, line(57.0, 16.0), &mut self.config.enabled);
        let trigger = button("Trigger Anti-AFK Now").padding(12.0).enabled(was_enabled);
        let size = trigger.width(&painter);
        if trigger.show(ui, area(left, line(86.0, 0.0).min.y, size, 36.0)).clicked() {
            core.anti_afk.trigger();
        }

        let label = |top: f32, height: f32, name: &str| {
            text::label(&painter, line(top, height), Align2::LEFT_CENTER, name, SMALL, s.muted);
            let top = line(top, height).min.y;
            move |width: f32, height: f32| area(left + 88.0, top, width, height)
        };
        let place = label(133.0, 30.0, "Action Key:")(100.0, 30.0).translate(egui::vec2(0.0, 3.0));
        if self.key_button(core, ui, place) {
            let hint = area(place.max.x + 8.0, place.min.y - 3.0, 120.0, place.height());
            text::label(&painter, hint, Align2::LEFT_CENTER, "Click to record", Font::regular(10.0), s.note);
        }

        let mut presses = f64::from(self.config.press_count);
        let place = label(173.0, 38.0, "Press Count:")(60.0, 38.0);
        NumberField::new("presses", 1.0..=10.0).boxed(3.0).show(ui, place, &mut presses);
        self.config.press_count = presses as u32;
        let mut minutes = self.config.minutes as f64;
        let place = label(221.0, 38.0, "Interval (min):")(60.0, 38.0);
        NumberField::new("minutes", 1.0..=120.0).boxed(3.0).show(ui, place, &mut minutes);
        self.config.minutes = minutes as u64;

        let countdown = CheckBox::new("Show countdown tooltip").color(s.muted);
        countdown.show(ui, line(269.0, 15.0), &mut self.config.countdown);
        let preview = button(if self.preview { "Hide Tooltip" } else { "Show Tooltip" }).id("preview").padding(12.0);
        let size = preview.width(&painter);
        if preview.show(ui, area(left, line(299.0, 0.0).min.y, size, 36.0)).clicked() {
            self.preview = !self.preview;
        }
        let mut size = f64::from(self.config.note_size);
        let place = label(340.0, 38.0, "Tooltip Size (%):")(60.0, 38.0);
        NumberField::new("size", 50.0..=200.0).step(10.0).boxed(0.0).show(ui, place, &mut size);
        self.config.note_size = size as u32;

        let mut only = self.config.only_chosen;
        CheckBox::new(ONLY).color(s.muted).hint(ONLY_HINT).show(ui, line(388.0, 15.0), &mut only);
        if only != self.config.only_chosen {
            self.set_only_chosen(core, only);
        }
        let caption = self.choose_caption();
        let choose = button(&caption).id("choose accounts").padding(12.0);
        let size = choose.width(&painter);
        if choose.show(ui, area(left, line(412.0, 0.0).min.y, size, 36.0)).clicked() {
            core.act(App::ask_for_anti_afk_accounts);
        }
    }

    /// Without any chosen account they are asked for first, the setting follows with them.
    fn set_only_chosen(&mut self, core: &mut Core, on: bool) {
        if on && self.config.accounts.is_empty() {
            core.act(App::ask_for_anti_afk_accounts);
        } else {
            self.config.only_chosen = on;
        }
    }

    fn choose_caption(&self) -> String {
        match self.config.accounts.len() {
            0 => "Choose Accounts".into(),
            count => format!("Choose Accounts ({count} chosen)"),
        }
    }

    /// Returns whether the next key or mouse button is taken.
    fn key_button(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) -> bool {
        let recording = core.recorder.is_on(RECORDING);
        if recording {
            let pressed = ui.input(|input| {
                input.events.iter().find_map(|event| match event {
                    Event::PointerButton { pos, button, pressed: true, .. } => Some((*pos, *button)),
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
        let name = if recording { "...".into() } else { self.config.key.to_uppercase() };
        let key = button(&name).id("key").font(Font::bold(11.0)).left().radius(3.0);
        let clicked = key.show(ui, rect).clicked();
        if ui.input(|input| input.pointer.primary_released()) && std::mem::take(&mut self.picked_click) {
            return recording;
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
        recording
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_without_a_use_are_not_taken() {
        for name in ["w", "ş", "ı", "5", "'", "space", "f12", "altgr", "numpadenter"] {
            assert!(usable(name), "{name}");
        }
        for name in ["", "esc", "f13", "+", "€"] {
            assert!(!usable(name), "{name}");
        }
    }
}
