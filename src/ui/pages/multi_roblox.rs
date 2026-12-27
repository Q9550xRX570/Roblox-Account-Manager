//! Allows more than one Roblox client at a time.

use egui::{Align2, Color32, Rect, Ui};

use crate::core::Stop;
use crate::features::multi_roblox::{Method, Refusal};
use crate::ui::account_row::SMALL;
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::pages::heading;
use crate::ui::pages::modern::{self, FromRight};
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{CheckBox, area, button, radio_row};

const ABOUT: &str = "Allows multiple Roblox instances to run simultaneously. \
    Choose Default (mutex) or Handle64 (Sysinternals) method.";
const DEFAULT_TIP: &str = "Uses a Windows mutex (ROBLOX_singletonEvent) to allow multiple\n\
    Roblox instances. Works without administrator rights.\n\
    Also applies the Error 773 (cookie lock) fix automatically.";
const HANDLE64_TIP: &str = "Uses handle64.exe (Sysinternals) to close the singleton handle\n\
    in each Roblox process as it launches. More reliable but\n\
    REQUIRES administrator privileges and handle64.exe to be present.";
const DOWNLOAD_TIP: &str = "Downloads handle64.exe from Sysinternals (Microsoft)\n\
    and saves it to the AccountManagerData folder.";

pub struct MultiRobloxPage {
    /// Whether Handle64 is there.
    pub has_tool: bool,
    pub downloading: bool,
    /// It is stopping or waits for an answer.
    pub busy: bool,
    /// What is starting, and what ends that.
    pub attempt: Option<(Method, Stop)>,
    /// What is in the way of the start.
    pub waits_for: Option<Refusal>,
}

impl MultiRobloxPage {
    pub fn new(core: &Core) -> Self {
        Self {
            has_tool: core.multi_roblox.tool().is_some(),
            downloading: false,
            busy: false,
            attempt: None,
            waits_for: None,
        }
    }

    fn status(&self, core: &Core, method: Method) -> (String, Color32) {
        let s = style();
        match (core.multi_roblox.running(), &self.waits_for) {
            (Some(running), _) if running == method => (format!("Running ({})", method.name()), s.success),
            (_, Some(Refusal::RobloxIsRunning)) => ("Waiting for Roblox to close".to_owned(), s.note),
            (_, Some(Refusal::FilesInUse)) => ("Waiting, login files are in use".to_owned(), s.note),
            (_, Some(_)) => ("Waiting for a launch to finish".to_owned(), s.note),
            _ => ("Disabled".to_owned(), s.error),
        }
    }

    /// The name of the download button and whether it can be used.
    fn download(&self) -> (&'static str, bool) {
        match (self.downloading, self.has_tool) {
            (true, _) => ("Downloading...", false),
            (_, true) => ("Downloaded", false),
            _ => ("Download Handle64", true),
        }
    }

    /// The modern interface.
    fn cards(&self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let method = Method::load(&core.settings);
        let (status, color) = self.status(core, method);
        modern::state(ui.painter(), FromRight::head(ui, rect).rest(), &status, color);
        let body = modern::about(ui, rect, "Lets more than one Roblox run at the same time.");

        modern::show_form(core, ui, body, |form| {
            form.section("MULTI ROBLOX");
            let enabled = form.core.settings.flag("multi_roblox_enabled", false);
            if let Some(on) = form.check_box("Enable Multi Roblox", enabled, true, "") {
                form.core.act(move |app| app.set_multi_roblox(on));
            }
            form.about("If Roblox is open, it starts as soon as Roblox is closed.");

            form.section("METHOD");
            for (option, name, enabled, about, tip) in [
                (Method::Default, "Default", true, "Works without administrator rights.", DEFAULT_TIP),
                (
                    Method::Handle64,
                    "Handle64",
                    self.has_tool,
                    "Needs administrator rights and the Handle64 tool.",
                    HANDLE64_TIP,
                ),
            ] {
                if form.option_if(name, option == method, enabled, tip) {
                    form.core.act(move |app| app.set_multi_roblox_method(option));
                }
                form.about_option(about);
            }

            form.section("HANDLE64");
            let row = form.row(24.0);
            form.caption(row, "Sysinternals Handle64", "");
            let s = style();
            let (state, color) = if self.has_tool { ("Found", s.success) } else { ("Not found", s.muted) };
            modern::state(form.ui.painter(), row, state, color);
            let (caption, enabled) = self.download();
            if form.wide_button(caption, |button| button.id("handle64").enabled(enabled).tip(DOWNLOAD_TIP)).clicked() {
                form.core.act(App::download_handle64);
            }
        });
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        if s.modern {
            return self.cards(core, ui, rect);
        }
        let (left, width) = (rect.min.x + 10.0, rect.width() - 20.0);
        let line = |top: f32, height: f32| area(left, rect.min.y + top, width, height);
        let painter = ui.painter().clone();
        let label = |rect: Rect, text: &str, font: Font, color| {
            text::label(&painter, rect, Align2::LEFT_CENTER, text, font, color);
        };
        let method = Method::load(&core.settings);
        heading(ui, line(10.0, 17.0), "Multi Roblox");
        let (status, color) = self.status(core, method);
        text::label(&painter, line(10.0, 17.0), Align2::RIGHT_CENTER, &format!("Status: {status}"), SMALL, color);
        let about = Font::regular(10.0);
        let lines = text::wrap(ui.ctx(), ABOUT, about, width);
        for (index, words) in lines.iter().enumerate() {
            label(line(35.0 + (index as f32 * 13.3).floor(), 14.0), words, about, s.muted);
        }
        let more = (lines.len().max(1) - 1) as f32 * 13.0;
        let line = |top: f32, height: f32| line(top + more, height);

        let mut enabled = core.settings.flag("multi_roblox_enabled", false);
        let place = line(57.0, 16.0);
        if CheckBox::new("Enable Multi Roblox").font(Font::bold(12.0)).show(ui, place, &mut enabled) {
            core.act(move |app| app.set_multi_roblox(enabled));
        }

        let row = line(89.0, 17.0);
        label(row, "Method:", SMALL, s.muted);
        let choices = [("Default", true, DEFAULT_TIP), ("Handle64", self.has_tool, HANDLE64_TIP)];
        let row = row.with_min_x(left + 88.0);
        if let Some(index) = radio_row(ui, row, &choices, usize::from(method == Method::Handle64), 8.0) {
            let method = [Method::Default, Method::Handle64][index];
            core.act(move |app| app.set_multi_roblox_method(method));
        }

        let row = line(116.0, 32.0);
        label(row, "Handle64:", SMALL, s.muted);
        let (state, color) =
            if self.has_tool { ("[handle64 found]", s.success) } else { ("[handle64 not found]", s.error) };
        label(row.with_min_x(left + 88.0), state, about, color);
        let next = left + 88.0 + text::text_width(ui.ctx(), state, about).ceil() + 8.0;
        let (caption, enabled) = self.download();
        let download = button(caption).id("handle64").radius(3.0).enabled(enabled).tip(DOWNLOAD_TIP);
        let size = download.width(&painter);
        if download.show(ui, area(next, row.min.y + 4.0, size, 32.0)).clicked() {
            core.act(App::download_handle64);
        }
    }
}
