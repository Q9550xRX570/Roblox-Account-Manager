//! Allows more than one Roblox client at a time.

use egui::{Align2, Rect, Ui};

use crate::core::Stop;
use crate::features::multi_roblox::{Method, Refusal};
use crate::ui::account_row::SMALL;
use crate::ui::app::{App, Core};
use crate::ui::fonts::Font;
use crate::ui::pages::heading;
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

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let (left, width) = (rect.min.x + 10.0, rect.width() - 20.0);
        let line = |top: f32, height: f32| area(left, rect.min.y + top, width, height);
        let painter = ui.painter().clone();
        let label = |rect: Rect, text: &str, font: Font, color| {
            text::label(&painter, rect, Align2::LEFT_CENTER, text, font, color);
        };
        let method = Method::load(&core.settings);
        heading(ui, line(10.0, 17.0), "Multi Roblox");
        let (status, color) = match (core.multi_roblox.running(), &self.waits_for) {
            (Some(running), _) if running == method => (format!("Status: Running ({})", method.name()), s.success),
            (_, Some(Refusal::RobloxIsRunning)) => ("Status: Waiting for Roblox to close".to_owned(), s.note),
            (_, Some(Refusal::FilesInUse)) => ("Status: Waiting, login files are in use".to_owned(), s.note),
            (_, Some(_)) => ("Status: Waiting for a launch to finish".to_owned(), s.note),
            _ => ("Status: Disabled".to_owned(), s.error),
        };
        text::label(&painter, line(10.0, 17.0), Align2::RIGHT_CENTER, &status, SMALL, color);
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
        let caption = match (self.downloading, self.has_tool) {
            (true, _) => "Downloading...",
            (_, true) => "Downloaded",
            _ => "Download Handle64",
        };
        let download =
            button(caption).id("handle64").radius(3.0).enabled(!self.downloading && !self.has_tool).tip(DOWNLOAD_TIP);
        let size = download.width(&painter);
        if download.show(ui, area(next, row.min.y + 4.0, size, 32.0)).clicked() {
            core.act(App::download_handle64);
        }
    }
}
