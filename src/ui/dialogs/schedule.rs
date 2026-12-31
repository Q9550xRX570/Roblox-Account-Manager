//! Plans when presets start and end.

use egui::{Align2, Rect, Ui, Vec2, pos2, vec2};

use super::{ButtonRow, Dialog, dialog_button, modern};
use crate::features::schedule::{DAYS, Entry, read_time, show_time};
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::icons::Icon;
use crate::ui::pages::form::font;
use crate::ui::pages::modern::{SMALL, card, empty, with_scroll_bar};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Field, ListBox, Look, Selection, area, button, combo, list_frame};

const ABOUT: &str = "Presets start and end at these times while the program is open, without asking. At the end only \
                     clients are closed that the schedule has started.";

pub struct ScheduleWindow {
    presets: Vec<String>,
    entries: Vec<Entry>,
    selection: Selection,
    preset: usize,
    days: [bool; 7],
    start: String,
    stop: String,
    error: &'static str,
}

impl ScheduleWindow {
    pub fn new(core: &Core) -> Self {
        Self {
            presets: core.presets.list().into_iter().map(|preset| preset.name).collect(),
            entries: core.schedule.list(),
            selection: Selection::single(),
            preset: 0,
            days: [true; 7],
            start: "22:00".into(),
            stop: String::new(),
            error: "",
        }
    }

    fn save(&mut self, core: &mut Core) {
        let entries = self.entries.clone();
        if let Err(error) = core.schedule.change(|saved| *saved = entries) {
            core.show_error("Schedule", format!("The schedule could not be saved:\n{error}"));
        }
        core.act(App::update_schedule);
    }

    fn add(&mut self, core: &mut Core) {
        let stop = self.stop.trim();
        let times = (read_time(&self.start), read_time(stop));
        self.error = match (self.presets.get(self.preset), times) {
            (None, _) => "Save a preset first, in the menu of the Join button.",
            (_, (None, _)) => "Enter the start like 22:00.",
            (_, (_, None)) if !stop.is_empty() => "Enter the end like 06:00, or leave it empty.",
            (_, (start, stop)) if start == stop => "The start and the end are the same.",
            _ if !self.days.contains(&true) => "Choose at least one day.",
            _ => "",
        };
        if let (Some(preset), (Some(start), stop), "") = (self.presets.get(self.preset), times, self.error) {
            self.entries.push(Entry { preset: preset.clone(), on: true, days: self.days, start, stop });
            self.save(core);
        }
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (inner, height) = if s.modern { (with_scroll_bar(rect), 46.0) } else { (list_frame(ui, rect), 26.0) };
        if self.entries.is_empty() {
            if s.modern {
                return empty(ui, rect, Icon::Clock, "Nothing planned", "Choose a preset and a time below.");
            }
            let line = area(inner.min.x + 9.0, inner.min.y, inner.width() - 9.0, 22.0);
            text::label(ui.painter(), line, Align2::LEFT_CENTER, "Nothing planned.", SMALL, s.muted);
            return;
        }
        let entries = &self.entries;
        let list = ListBox { height, count: entries.len(), selection: &mut self.selection };
        list.show(ui, "schedule", inner, |ui, index, row, selected| {
            let place = if s.modern { Rect::from_min_max(row.min, pos2(rect.max.x, row.max.y - 6.0)) } else { row };
            if s.modern {
                ui.painter().add(card(place, selected, ui.rect_contains_pointer(place)));
            } else if selected {
                ui.painter().rect_filled(place, 0.0, s.select);
            }
            let entry = &entries[index];
            let room = Rect::from_min_max(pos2(place.min.x + 14.0, place.min.y), pos2(place.max.x - 12.0, place.max.y));
            let (name, words) = if entry.on { (s.text, s.text) } else { (s.muted, s.muted) };
            let left = room.with_max_x(room.min.x + (room.width() * 0.4).floor());
            text::elided(
                ui.painter(),
                left,
                Align2::LEFT_CENTER,
                &entry.preset,
                Font::semibold(12.0),
                name,
                Elide::Right,
            );
            let label = if entry.on { entry.describe() } else { format!("{} (off)", entry.describe()) };
            let rest = room.with_min_x(left.max.x + 12.0);
            text::elided(ui.painter(), rest, Align2::RIGHT_CENTER, &label, SMALL, words, Elide::Right);
        });
    }

    /// The fields for a new entry, 78 pixels high.
    fn fields(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let row = |top: f32| area(rect.min.x, rect.min.y + top, rect.width(), 34.0);
        let add = dialog_button("Add").icon(Icon::Plus);
        let width = add.width(ui.painter());
        let first = row(0.0);
        if add.show(ui, first.with_min_x(first.max.x - width)).clicked() {
            self.add(core);
        }
        let end = first.max.x - width - 8.0;
        let stop = area(end - 76.0, first.min.y, 76.0, 34.0);
        let start = area(stop.min.x - 6.0 - 76.0, first.min.y, 76.0, 34.0);
        Field::new("start", &mut self.start).placeholder("Start").font(font()).show(ui, start);
        Field::new("stop", &mut self.stop).placeholder("End").font(font()).show(ui, stop);
        let place = first.with_max_x(start.min.x - 8.0);
        if let Some(preset) = combo(ui, "preset", place, &self.presets, self.preset, font(), !self.presets.is_empty()) {
            self.preset = preset;
        }
        let second = row(44.0);
        for (index, name) in DAYS.into_iter().enumerate() {
            let place = area(second.min.x + index as f32 * 46.0, second.min.y, 42.0, 26.0);
            let day = button(name).look(Look::GroupTab(self.days[index])).font(Font::regular(11.0)).padding(4.0);
            if day.show(ui, place).clicked() {
                self.days[index] = !self.days[index];
            }
        }
        let rest = second.with_min_x(second.min.x + 7.0 * 46.0 + 6.0).with_max_y(second.min.y + 26.0);
        text::elided(ui.painter(), rest, Align2::LEFT_CENTER, self.error, SMALL, s.error, Elide::Right);
    }
}

impl Dialog for ScheduleWindow {
    fn title(&self) -> String {
        "Schedule".into()
    }

    fn size(&self, _ctx: &egui::Context) -> Vec2 {
        if style().modern { vec2(680.0, 500.0) } else { vec2(640.0, 440.0) }
    }

    fn min_size(&self) -> Option<Vec2> {
        Some(vec2(560.0, 380.0))
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let window = ui.max_rect();
        let body = if style().modern {
            modern::body(ui)
        } else {
            Rect::from_min_max(window.min + vec2(16.0, 14.0), window.max - vec2(16.0, 60.0))
        };
        let body = modern::about(ui, body, ABOUT);
        self.list(ui, body.with_max_y(body.max.y - 88.0));
        self.fields(core, ui, body.with_min_y(body.max.y - 78.0));
        let chosen = self.selection.one().filter(|row| *row < self.entries.len());
        let is_on = chosen.is_none_or(|row| self.entries[row].on);
        let labels = [if is_on { "Turn Off" } else { "Turn On" }, "Remove", "Close"];
        let disabled: &[usize] = if chosen.is_some() { &[] } else { &[0, 1] };
        let buttons = ButtonRow { main: None, ..ButtonRow::wide(&labels).default(None).disabled(disabled) };
        match (buttons.show(ui, window.max.x - 16.0, window.max.y - 46.0), chosen) {
            (Some(2), _) => return false,
            (Some(0), Some(row)) => {
                self.entries[row].on = !self.entries[row].on;
                self.save(core);
            }
            (Some(1), Some(row)) => {
                self.entries.remove(row);
                self.selection.clear();
                self.save(core);
            }
            _ => {}
        }
        // The same time is shown the same way.
        if !ui.memory(|memory| memory.focused().is_some()) {
            for text in [&mut self.start, &mut self.stop] {
                if let Some(time) = read_time(text) {
                    *text = show_time(time);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::presets::Preset;
    use crate::ui::headless::testing;

    #[test]
    fn wrong_input_is_explained_and_the_rest_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        let core = &mut stage.app.core;
        let mut window = ScheduleWindow::new(core);
        window.add(core);
        assert!(window.error.starts_with("Save a preset first"));
        core.presets.save(Preset { name: "P".into(), accounts: vec!["A".into()], ..Preset::default() }).unwrap();
        let mut window = ScheduleWindow::new(core);
        for (start, stop, error) in
            [("x", "", "Enter the start"), ("7", "x", "Enter the end"), ("7", "7:00", "The start")]
        {
            (window.start, window.stop) = (start.into(), stop.into());
            window.add(core);
            assert!(window.error.starts_with(error), "{}", window.error);
        }
        assert!(core.schedule.list().is_empty());
        window.stop = "9".into();
        window.add(core);
        assert_eq!(core.schedule.list()[0].describe(), "Every day at 07:00 until 09:00");
    }
}
