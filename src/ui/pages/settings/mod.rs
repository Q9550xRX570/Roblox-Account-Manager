//! Everything that can be changed, split into sections.

mod donations;
mod form;
mod general;
pub mod roblox;
mod roblox_editor;
pub mod themes;

use egui::{Rect, Ui, pos2};

use super::super::app::Core;
use super::super::fonts::Font;
use super::super::style::style;
use super::super::text;
use super::super::widgets::motion::fade_in;
use super::super::widgets::{Look, Scroll, area, button, clipped};
use form::Form;

const COLUMN: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    General,
    Roblox,
    Themes,
    Misc,
    Developer,
    Donations,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Roblox,
        Self::Themes,
        Self::Misc,
        Self::Developer,
        Self::Donations,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Roblox => "Roblox",
            Self::Themes => "Themes",
            Self::Misc => "Misc",
            Self::Developer => "Developer",
            Self::Donations => "Donations",
        }
    }
}

pub struct SettingsPage {
    section: Section,
    /// When the section was opened, unknown until it is drawn.
    opened_at: Option<f64>,
    /// Height of the contents of the section when it was drawn last.
    height: f32,
    pub general: general::General,
    pub roblox: roblox::Roblox,
    pub themes: themes::Themes,
}

impl SettingsPage {
    pub fn new(core: &Core) -> Self {
        Self {
            section: Section::General,
            opened_at: Some(f64::MIN),
            height: 0.0,
            general: general::General::new(core),
            roblox: roblox::Roblox::new(core),
            themes: themes::Themes::new(core),
        }
    }

    pub fn open(&mut self, section: Section) {
        self.section = section;
        self.opened_at = None;
        self.height = 0.0;
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        self.sections(
            core,
            ui,
            area(rect.min.x, rect.min.y, COLUMN, rect.height()),
        );
        let rect = Rect::from_min_max(pos2(rect.min.x + COLUMN, rect.min.y), rect.max);
        let now = ui.input(|input| input.time);
        let opened_at = *self.opened_at.get_or_insert(now);
        let opacity = fade_in(ui, (now - opened_at) as f32, 0.15);
        ui.scope(|ui| {
            ui.set_opacity(opacity);
            match self.section {
                Section::Themes => self.themes.show(core, ui, rect),
                Section::Donations => donations::show(core, ui, rect),
                _ => self.form(core, ui, rect),
            }
        });
    }

    fn sections(&self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let s = style();
        let line = area(rect.max.x - 1.0, rect.min.y, 1.0, rect.height());
        ui.painter().rect_filled(line, 0.0, s.line);
        let title = area(rect.min.x + 12.0, rect.min.y + 10.0, rect.width(), 12.0);
        text::spaced(ui.painter(), title, "Settings", Font::bold(9.0), s.muted);
        for (index, section) in Section::ALL.into_iter().enumerate() {
            let checked = section == self.section;
            let place = area(
                rect.min.x,
                rect.min.y + 30.0 + index as f32 * 36.0,
                rect.width(),
                34.0,
            );
            let font = if checked {
                Font::bold(12.0)
            } else {
                Font::regular(12.0)
            };
            if button(section.name())
                .look(Look::Tab(checked))
                .font(font)
                .left()
                .show(ui, place)
                .clicked()
                && !checked
            {
                // Afterwards, so a field of this section notices that it is left.
                core.act(move |app| app.pages.settings.open(section));
            }
        }
    }

    /// The sections that are a list of controls.
    fn form(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let scroll = Scroll::vertical(ui, ("settings", self.section), rect, self.height);
        let (view, origin) = (scroll.view, scroll.origin());
        let height = clipped(ui, self.section, view, |ui| {
            let mut form = Form::new(core, ui, origin, view.width());
            match self.section {
                Section::General => self.general.show(&mut form),
                Section::Roblox => self.roblox.show(&mut form),
                _ => {}
            }
            form.height()
        });
        if height != self.height {
            self.height = height;
            ui.ctx().request_repaint();
        }
        scroll.finish(ui);
    }
}

#[cfg(test)]
mod testing {
    use egui::{Pos2, pos2, vec2};

    use super::Section;
    use crate::ui::headless::{Stage, testing};
    use crate::ui::host::Shell;
    use crate::ui::pages::Page;
    use crate::ui::window::{WindowKey, WindowNews};

    /// Place of the contents in the window.
    const EDGE: Pos2 = pos2(288.0, 32.0);

    /// The program with a section of the settings in its whole length.
    pub fn stage(folder: &std::path::Path, section: Section) -> Stage {
        let mut stage = testing::stage(folder);
        stage.app.news(
            WindowKey::Main,
            WindowNews::Resized(EDGE.to_vec2() + vec2(333.0, 1400.0)),
        );
        stage.app.open_page(Page::Settings);
        stage.app.pages.settings.open(section);
        stage.settle();
        stage
    }

    /// The place in the window for a place in the section.
    pub fn at(x: f32, y: f32) -> Pos2 {
        EDGE + vec2(x, y)
    }
}
