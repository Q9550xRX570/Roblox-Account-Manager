//! Offers a newer version.

use std::time::Duration;

use egui::{Align2, Ui, Vec2, vec2};

use super::Dialog;
use crate::core::APP_VERSION;
use crate::features::updater::{self, Release};
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::style::style;
use crate::ui::text;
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
        Self {
            release,
            state: State::Offer,
        }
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

impl Dialog for Update {
    fn title(&self) -> String {
        "Update Available".into()
    }

    fn size(&self, _: &egui::Context) -> Vec2 {
        vec2(
            440.0,
            if self.release.notes.is_empty() {
                290.0
            } else {
                420.0
            },
        )
    }

    fn show(&mut self, core: &mut Core, ui: &mut Ui) -> bool {
        const LEFT: f32 = 24.0;
        const WIDTH: f32 = 392.0;
        let s = style();
        let has_notes = !self.release.notes.is_empty();
        let label = |ui: &Ui, top: f32, height: f32, words: &str, font: Font, color| {
            text::label(
                ui.painter(),
                area(38.0, top, 364.0, height),
                Align2::LEFT_CENTER,
                words,
                font,
                color,
            );
        };
        let title = area(LEFT, 20.0, WIDTH, if has_notes { 20.0 } else { 33.0 });
        text::label(
            ui.painter(),
            title,
            Align2::LEFT_CENTER,
            "Update Available",
            Font::bold(15.0),
            s.text,
        );
        let card = title.max.y + 12.0;
        ui.painter()
            .rect_filled(area(LEFT, card, WIDTH, 57.0), 0.0, s.panel);
        let current = format!("Your version is outdated:  v{APP_VERSION}");
        label(
            ui,
            card + 10.0,
            16.0,
            &current,
            Font::regular(12.0),
            s.muted,
        );
        let latest = format!("Latest version:  v{}", self.release.version);
        label(
            ui,
            card + 30.0,
            17.0,
            &latest,
            Font::semibold(13.0),
            s.accent_text,
        );
        let mut top = card + 57.0 + 12.0;
        if has_notes {
            let notes = TextArea::new("notes", &mut self.release.notes)
                .font(Font::regular(11.0))
                .read_only();
            notes.show(ui, area(LEFT, top, WIDTH, 148.0));
            top += 160.0;
        }

        let ready = matches!(self.state, State::Offer | State::Failed(_));
        let wide = |caption: &str, ui: &mut Ui, rect, tip: &str| {
            let button = button(caption)
                .look(Look::Choice(false))
                .font(Font::regular(12.0))
                .left()
                .padding(14.0);
            button.enabled(ready).tip(tip).show(ui, rect).clicked()
        };
        let place = area(LEFT, top + 3.0, WIDTH, 40.0);
        let mut status = "";
        match &self.state {
            State::Loading(part) => {
                status = "Starting download...";
                let caption = format!("Downloading...  {part}%");
                let button = button(&caption)
                    .look(Look::Choice(false))
                    .font(Font::regular(12.0))
                    .left()
                    .padding(14.0);
                button
                    .enabled(false)
                    .progress(f32::from(*part) / 100.0)
                    .show(ui, place);
            }
            State::Done => {
                status = "The app will close and install the update.";
                let button = button("Downloaded. Closing...")
                    .look(Look::Success)
                    .font(Font::regular(12.0));
                button
                    .left()
                    .padding(14.0)
                    .radius(4.0)
                    .enabled(false)
                    .show(ui, place);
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
        let line = area(
            LEFT,
            place.max.y + if has_notes { 9.0 } else { 17.0 },
            WIDTH,
            15.0,
        );
        let shown = text::elided(
            ui.painter(),
            line,
            Align2::LEFT_CENTER,
            status,
            small,
            s.muted,
            text::Elide::Right,
        );
        if text::width(ui.painter(), status, small) > shown.width() {
            let response = ui.interact(line, ui.scope_id().with("status"), egui::Sense::hover());
            crate::ui::widgets::tip(ui, &response, status);
        }

        let captions = ["Manual Download", "Skip This Version", "Ignore"];
        let hints = captions
            .map(|caption| text::width(ui.painter(), caption, Font::regular(12.0)).ceil() + 30.0);
        let bottom = self.size(ui.ctx()).y - 60.0;
        let mut left = LEFT;
        let mut pressed = None;
        for (index, width) in share(&hints, WIDTH - 16.0).into_iter().enumerate() {
            let tip = if index == 1 {
                "Do not show this update again. A newer version will still be offered."
            } else {
                ""
            };
            if wide(captions[index], ui, area(left, bottom, width, 40.0), tip) {
                pressed = Some(index);
            }
            left += width + 8.0;
        }
        match pressed {
            Some(0) => core.open_link(&updater::releases_page()),
            Some(1) => core.save_setting("skipped_update_version", self.release.version.as_str()),
            _ => {}
        }
        pressed.is_none()
    }

    fn dismiss(&mut self, _: &mut Core) -> bool {
        !matches!(self.state, State::Done)
    }
}
