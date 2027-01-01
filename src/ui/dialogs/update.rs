//! Offers a newer version.

use std::time::Duration;

use egui::{Align2, Ui, Vec2, vec2};

use super::{ButtonRow, Dialog, modern};
use crate::core::APP_VERSION;
use crate::features::updater::{self, Release};
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::pages::form::font;
use crate::ui::pages::modern::{NAME, SMALL, card};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{Look, TextArea, area, button, share};

#[derive(Clone, Debug, PartialEq)]
enum State {
    Offer,
    Failed(String),
    /// Percent.
    Loading(u8),
    Done,
}

pub struct Update {
    release: Release,
    state: State,
}

impl Update {
    pub fn new(release: Release) -> Self {
        Self { release, state: State::Offer }
    }

    fn download(&mut self, core: &mut Core) {
        self.state = State::Loading(0);
        let program = core.program.clone();
        let tasks = core.tasks.clone();
        let progress = move |part| {
            tasks.post(move |app| {
                if let Some(dialog) = app.core.dialogs.find::<Self>() {
                    dialog.state = State::Loading(part);
                }
            });
        };
        core.tasks.run(
            "update",
            move || updater::update(&program, progress),
            |app, result| {
                let done = result.is_ok();
                if let Some(dialog) = app.core.dialogs.find::<Self>() {
                    dialog.state = result.map_or_else(State::Failed, |()| State::Done);
                }
                if done {
                    app.core.after(Duration::from_millis(1500), App::restart);
                }
            },
        );
    }
}

/// Why the user does not see the update again.
const SKIP: &str = "Do not show this update again. A newer version will still be offered.";
/// Width of the contents in the modern interface.
const WIDTH: f32 = 440.0;

impl Update {
    /// What happens now, and how much of it is done.
    fn progress(&self) -> (String, Option<f32>) {
        match &self.state {
            State::Offer => (String::new(), None),
            State::Failed(problem) => (format!("Download failed: {problem}"), None),
            State::Loading(part) => (format!("Downloading...  {part}%"), Some(f32::from(*part) / 100.0)),
            State::Done => ("Downloaded. The app will close and install the update.".into(), Some(1.0)),
        }
    }

    /// The modern interface.
    fn show_modern(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        let s = style();
        let body = modern::body(ui);
        let versions = body.with_max_y(body.min.y + 62.0);
        ui.painter().add(card(versions, false, false));
        let latest = format!("Version {} is available", self.release.version);
        let current = format!("You have version {APP_VERSION}");
        for (words, font, color, y) in [(latest, NAME, s.text, -18.0), (current, SMALL, s.muted, 2.0)] {
            let line = area(versions.min.x + 16.0, versions.center().y + y, versions.width() - 32.0, 16.0);
            text::elided(ui.painter(), line, Align2::LEFT_CENTER, &words, font, color, Elide::Right);
        }
        let mut top = versions.max.y + 10.0;
        if !self.release.notes.is_empty() {
            let notes = TextArea::new("notes", &mut self.release.notes).font(font()).read_only();
            notes.show(ui, area(body.min.x, top, body.width(), 170.0));
            top += 180.0;
        }
        let (status, part) = self.progress();
        let line = area(body.min.x, top, body.width(), 16.0);
        let color = if matches!(self.state, State::Failed(_)) { s.error } else { s.muted };
        text::elided(ui.painter(), line, Align2::LEFT_CENTER, &status, SMALL, color, Elide::Right);
        let response = ui.interact(line, ui.scope_id().with("status"), egui::Sense::hover());
        if text::width(ui.painter(), &status, SMALL) > line.width() {
            crate::ui::widgets::tip(ui, &response, &status);
        }
        if let Some(part) = part {
            let track = area(body.min.x, top + 22.0, body.width(), 4.0);
            ui.painter().rect_filled(track, 2.0, s.line);
            ui.painter().rect_filled(track.with_max_x(track.min.x + track.width() * part), 2.0, s.accent);
        }

        let ready = matches!(self.state, State::Offer | State::Failed(_));
        let disabled: &[usize] = if ready { &[] } else { &[0, 1, 2, 3] };
        let mut row = ButtonRow::wide(&["Download", "Skip This Version", "Ignore", "Manual Download"]);
        row.aside = 1;
        match row.default(None).disabled(disabled).show(ui, 0.0, 0.0) {
            Some(0) => {
                self.download(core);
                true
            }
            Some(index) => {
                self.leave(core, [0, 1, 2, 0][index]);
                false
            }
            None => true,
        }
    }

    /// The user does not want the download: opens the page of it, skips the version or does nothing.
    fn leave(&self, core: &mut Core, choice: usize) {
        match choice {
            0 => core.open_link(&updater::releases_page()),
            1 => core.save_setting("skipped_update_version", self.release.version.as_str()),
            _ => {}
        }
    }
}

impl Dialog for Update {
    fn title(&self) -> String {
        "Update Available".into()
    }

    fn size(&self, _: &egui::Context) -> Vec2 {
        let notes = !self.release.notes.is_empty();
        if style().modern {
            let status = if self.state == State::Offer { 0.0 } else { 36.0 };
            return modern::size(WIDTH, 62.0 + if notes { 180.0 } else { 0.0 } + status);
        }
        vec2(440.0, if notes { 420.0 } else { 290.0 })
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        const LEFT: f32 = 24.0;
        const WIDTH: f32 = 392.0;
        let s = style();
        if s.modern {
            return self.show_modern(core, ui);
        }
        let has_notes = !self.release.notes.is_empty();
        let label = |ui: &Ui, top: f32, height: f32, words: &str, font: Font, color| {
            text::label(ui.painter(), area(38.0, top, 364.0, height), Align2::LEFT_CENTER, words, font, color);
        };
        let title = area(LEFT, 20.0, WIDTH, if has_notes { 20.0 } else { 33.0 });
        text::label(ui.painter(), title, Align2::LEFT_CENTER, "Update Available", Font::bold(15.0), s.text);
        let card = title.max.y + 12.0;
        ui.painter().rect_filled(area(LEFT, card, WIDTH, 57.0), 0.0, s.panel);
        let current = format!("Your version is outdated:  v{APP_VERSION}");
        label(ui, card + 10.0, 16.0, &current, Font::regular(12.0), s.muted);
        let latest = format!("Latest version:  v{}", self.release.version);
        label(ui, card + 30.0, 17.0, &latest, Font::semibold(13.0), s.accent_text);
        let mut top = card + 57.0 + 12.0;
        if has_notes {
            let notes = TextArea::new("notes", &mut self.release.notes).font(Font::regular(11.0)).read_only();
            notes.show(ui, area(LEFT, top, WIDTH, 148.0));
            top += 160.0;
        }

        let ready = matches!(self.state, State::Offer | State::Failed(_));
        let wide = |caption: &str, ui: &mut Ui, rect, tip: &str| {
            let button = button(caption).look(Look::Choice(false)).font(Font::regular(12.0)).left().padding(14.0);
            button.enabled(ready).tip(tip).show(ui, rect).clicked()
        };
        let place = area(LEFT, top + 3.0, WIDTH, 40.0);
        let mut status = "";
        match &self.state {
            State::Loading(part) => {
                status = "Starting download...";
                let caption = format!("Downloading...  {part}%");
                let button = button(&caption).look(Look::Choice(false)).font(Font::regular(12.0)).left().padding(14.0);
                button.enabled(false).progress(f32::from(*part) / 100.0).show(ui, place);
            }
            State::Done => {
                status = "The app will close and install the update.";
                let button = button("Downloaded. Closing...").look(Look::Success).font(Font::regular(12.0));
                button.left().padding(14.0).radius(4.0).enabled(false).show(ui, place);
            }
            State::Offer | State::Failed(_) => {
                if wide("Download Automatically", ui, place, "") {
                    self.download(core);
                }
            }
        }
        let failed;
        if let State::Failed(problem) = &self.state {
            failed = format!("Download failed: {problem}");
            status = &failed;
        }
        let small = Font::regular(11.0);
        let line = area(LEFT, place.max.y + if has_notes { 9.0 } else { 17.0 }, WIDTH, 15.0);
        let shown = text::elided(ui.painter(), line, Align2::LEFT_CENTER, status, small, s.muted, text::Elide::Right);
        if text::width(ui.painter(), status, small) > shown.width() {
            let response = ui.interact(line, ui.scope_id().with("status"), egui::Sense::hover());
            crate::ui::widgets::tip(ui, &response, status);
        }

        let captions = ["Manual Download", "Skip This Version", "Ignore"];
        let hints = captions.map(|caption| text::width(ui.painter(), caption, Font::regular(12.0)).ceil() + 30.0);
        let bottom = self.size(ui.ctx()).y - 60.0;
        let mut left = LEFT;
        let mut pressed = None;
        for (index, width) in share(&hints, WIDTH - 16.0).into_iter().enumerate() {
            let tip = if index == 1 { SKIP } else { "" };
            if wide(captions[index], ui, area(left, bottom, width, 40.0), tip) {
                pressed = Some(index);
            }
            left += width + 8.0;
        }
        if let Some(choice) = pressed {
            self.leave(core, choice);
        }
        pressed.is_none()
    }

    fn dismiss(&mut self, _: &mut Core) -> bool {
        // The program starts again when the download has ended, nobody would expect that without the window.
        !matches!(self.state, State::Loading(_) | State::Done)
    }
}
