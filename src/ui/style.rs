//! Colors as they are painted, taken from the active theme.

use std::cell::RefCell;
use std::rc::Rc;

use egui::Color32;

use crate::core::Settings;
use crate::theme::{Palette, Rgb, Role, Theme};

impl From<Rgb> for Color32 {
    fn from(color: Rgb) -> Self {
        Self::from_rgb(color.0, color.1, color.2)
    }
}

/// The user can choose between two arrangements of the main window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interface {
    /// Title bar, menu, list and the actions next to it.
    #[default]
    Classic,
    /// Round panels, accounts as cards and a bar at the bottom that starts them.
    Modern,
}

impl Interface {
    pub const SETTING: &str = "interface";
    pub const ALL: [Self; 2] = [Self::Classic, Self::Modern];

    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Modern => "Modern",
        }
    }

    pub fn load(settings: &Settings) -> Self {
        let name = settings.text(Self::SETTING);
        Self::ALL.into_iter().find(|interface| interface.name() == name).unwrap_or_default()
    }
}

/// Every color the interface paints with. With a background picture or video the
/// surfaces let some of it through, menus stay solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub bg: Color32,
    pub panel: Color32,
    pub input: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub select: Color32,
    pub note: Color32,
    pub accent: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub raised: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub accent_bright: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub accent_deep: Color32,
    pub on_accent: Color32,

    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub danger_surface: Color32,
    pub on_danger: Color32,
    pub success_surface: Color32,
    pub success_border: Color32,

    /// For menus, drop-down lists and tooltips.
    pub solid_panel: Color32,
    pub solid_select: Color32,
    pub solid_input: Color32,
    /// Window color without any transparency.
    pub solid_bg: Color32,

    /// Background media is shown behind the interface.
    pub media: bool,
    /// The interface with round corners and account cards, see [`Interface`].
    pub modern: bool,
    pub palette: Palette,
}

impl Style {
    pub fn new(palette: &Palette, media: bool, interface: Interface) -> Self {
        let solid = |role: Role| Color32::from(palette[role]);
        let surface = |role: Role, alpha: u8| {
            let Rgb(r, g, b) = palette[role];
            if media { Color32::from_rgba_unmultiplied(r, g, b, alpha) } else { solid(role) }
        };
        let hex = |value: u32| Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
        Self {
            bg: surface(Role::Bg, 60),
            panel: surface(Role::Panel, 160),
            input: surface(Role::Input, 180),
            text: solid(Role::Text),
            muted: solid(Role::Muted),
            line: solid(Role::Line),
            select: surface(Role::Select, 215),
            note: solid(Role::Note),
            accent: solid(Role::Accent),
            hover: surface(Role::Hover, 225),
            pressed: surface(Role::Pressed, 225),
            raised: surface(Role::Raised, 185),
            accent_hover: solid(Role::AccentHover),
            accent_pressed: solid(Role::AccentPressed),
            accent_bright: solid(Role::AccentBright),
            accent_soft: solid(Role::AccentSoft),
            accent_text: solid(Role::AccentText),
            accent_deep: solid(Role::AccentDeep),
            on_accent: solid(Role::OnAccent),
            success: hex(0x2ECC71),
            warning: hex(0xE8A020),
            error: hex(0xEF7676),
            danger_surface: hex(0x5A2A2A),
            on_danger: hex(0xFFFFFF),
            success_surface: hex(0x1E4D1E),
            success_border: hex(0x2E6D2E),
            solid_panel: solid(Role::Panel),
            solid_select: solid(Role::Select),
            solid_input: solid(Role::Input),
            solid_bg: solid(Role::Bg),
            media,
            modern: interface == Interface::Modern,
            palette: *palette,
        }
    }

    /// Radius of the corners of something this high.
    pub fn corner(&self, height: f32) -> f32 {
        if self.modern { (height * 0.28).clamp(0.0, 10.0) } else { 0.0 }
    }
}

thread_local! {
    static CURRENT: RefCell<Rc<Style>> = RefCell::new(Rc::new(Style::new(&Theme::default().colors, false, Interface::Classic)));
}

/// The active colors. The interface runs on one thread.
pub fn style() -> Rc<Style> {
    CURRENT.with(|current| current.borrow().clone())
}

pub fn set_style(new: Style) {
    CURRENT.with(|current| *current.borrow_mut() = Rc::new(new));
}
