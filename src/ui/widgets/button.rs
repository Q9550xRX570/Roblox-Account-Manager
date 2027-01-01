//! Push buttons.

use egui::{
    Align, Align2, AsIdSalt, Color32, Id, IdSalt, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
};

use super::motion::{Motion, animate, motion};
use super::{area, tip};
use crate::ui::fonts::{Font, Weight};
use crate::ui::icons::{self, Icon};
use crate::ui::style::{Style, style};
use crate::core::language::{shown, verbatim};
use crate::ui::text::{self, Elide};

/// The kinds of buttons, see [`Look::paint`] for their colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Normal,
    /// Only a border around the text.
    Clear,
    /// The most important button of a page.
    Primary,
    /// Entry of the navigation panel.
    Tab(bool),
    /// Tab above the account list.
    GroupTab(bool),
    /// Button of the title bar.
    Title,
    Close,
    /// Only the icon.
    Flat,
    /// Only the text.
    Plain,
    /// Tab without a border.
    TextTab(bool),
    /// One of several big options.
    Choice(bool),
    Danger,
    /// Deletes everything.
    Wipe,
    /// The same between other buttons.
    Erase,
    Success,
    /// In the color of the theme.
    Accent,
}

struct Paint {
    fill: Color32,
    line: Color32,
    text: Color32,
    icon: Color32,
}

impl Look {
    fn paint(self, s: &Style, hovered: bool, pressed: bool, enabled: bool) -> Paint {
        let none = Color32::TRANSPARENT;
        let active = hovered && enabled;
        let (fill, line, text) = match self {
            Self::Normal => (if active { s.select } else { s.input }, s.line, s.text),
            Self::Clear if s.modern => (if active { s.hover } else { s.raised }, s.line, s.text),
            Self::Clear => (none, s.line, s.text),
            Self::Primary => {
                let fill = if pressed && active {
                    s.pressed
                } else if active {
                    s.hover
                } else {
                    s.select
                };
                (fill, s.line, s.text)
            }
            Self::Tab(true) => (s.raised, if s.modern { none } else { s.hover }, s.text),
            Self::Tab(false) if active && s.modern => (s.input, none, s.text),
            Self::Tab(false) => (none, none, s.muted),
            Self::GroupTab(true) => (s.raised, s.hover, s.text),
            Self::GroupTab(false) if active => (s.raised, s.hover, s.muted),
            Self::GroupTab(false) => (none, none, s.muted),
            Self::Title if active => (s.select, none, s.text),
            Self::Close if active => (s.danger_surface, none, s.on_danger),
            Self::Title | Self::Close => (none, none, s.muted),
            Self::Flat => (none, none, s.text),
            Self::Plain => (none, none, if active { s.text } else { s.muted }),
            Self::TextTab(true) => (if active { s.select } else { none }, none, s.text),
            Self::TextTab(false) => (if active { s.select } else { none }, none, s.muted),
            Self::Choice(true) => (s.accent_deep, s.accent, s.text),
            Self::Choice(false) if active => (s.select, s.hover, s.text),
            Self::Choice(false) => (s.input, s.line, s.text),
            Self::Danger => (s.danger_surface, s.line, s.on_danger),
            Self::Wipe => (if active { s.danger_surface } else { none }, s.error, s.error),
            Self::Erase => (if active { s.danger_surface } else { s.input }, s.danger_surface, s.error),
            Self::Success => return Paint { fill: s.success_surface, line: s.success_border, text: s.text, icon: s.text },
            Self::Accent => {
                let fill = if pressed && active {
                    s.accent_pressed
                } else if active {
                    s.accent_hover
                } else {
                    s.accent
                };
                (fill, none, s.on_accent)
            }
        };
        let checked = matches!(self, Self::Tab(true));
        let icon = match (enabled, checked, active) {
            (false, ..) => s.line,
            (_, true, _) => s.accent_text,
            (_, _, true) => s.text,
            _ => s.muted,
        };
        Paint { fill, line, text: if enabled { text } else { s.muted }, icon }
    }

    fn radius(self, s: &Style, height: f32) -> f32 {
        match self {
            Self::GroupTab(_) if s.modern => height / 2.0,
            Self::GroupTab(_) => 3.0,
            _ => s.corner(height),
        }
    }

    /// Whether the border shows the keyboard focus.
    fn shows_focus(self) -> bool {
        matches!(self, Self::Normal | Self::Clear)
    }
}

pub struct Button<'a> {
    text: &'a str,
    salt: Option<IdSalt>,
    look: Look,
    font: Font,
    icon: Option<Icon>,
    align: Align,
    padding: f32,
    enabled: bool,
    elide: Elide,
    tip: &'a str,
    focus_ring: bool,
    radius: Option<f32>,
    progress: Option<f32>,
}

pub fn button(text: &str) -> Button<'_> {
    Button {
        text,
        salt: None,
        look: Look::Normal,
        font: Font::regular(11.0),
        icon: None,
        align: Align::Center,
        padding: 8.0,
        enabled: true,
        elide: Elide::None,
        tip: "",
        focus_ring: true,
        radius: None,
        progress: None,
    }
}

impl<'a> Button<'a> {
    /// Needed when a window has several buttons with the same text.
    pub fn id(mut self, salt: impl AsIdSalt) -> Self {
        self.salt = Some(IdSalt::new(salt));
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn left(mut self) -> Self {
        self.align = Align::Min;
        self
    }

    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn elide(mut self, elide: Elide) -> Self {
        self.elide = elide;
        self
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    /// Rounds the corners.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    /// Fills the button from the left, from 0 to 1.
    pub fn progress(mut self, part: f32) -> Self {
        self.progress = Some(part);
        self
    }

    pub fn no_focus_ring(mut self) -> Self {
        self.focus_ring = false;
        self
    }

    /// Width of the text with borders and padding.
    pub fn width(&self, painter: &Painter) -> f32 {
        let icon = if self.icon.is_some() { icons::SIZE + 4.0 } else { 0.0 };
        text::width(painter, self.text, self.font).ceil() + icon + (self.padding + 1.0) * 2.0
    }

    pub fn show(self, ui: &mut Ui, rect: Rect) -> Response {
        let id = ui.scope_id().with(self.salt.unwrap_or_else(|| IdSalt::new(("button", self.text))));
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, id, sense);
        if response.clicked() {
            response.request_focus();
        }
        let pressed = response.is_pointer_button_down_on();
        let s = style();
        let mut paint = self.look.paint(&s, response.hovered(), pressed, self.enabled);
        if self.progress.is_some() {
            paint.text = s.text;
        }
        let painter = ui.painter();
        let line = if self.focus_ring && self.look.shows_focus() && response.has_focus() {
            s.accent
        } else {
            paint.line
        };
        let part = self.progress.filter(|part| *part > 0.0);
        let usual = self.look.radius(&s, rect.height());
        let radius = self.radius.unwrap_or(if part.is_some() { 4.0 } else { 0.0 }).max(usual);
        painter.rect(rect, radius, paint.fill, Stroke::new(1.0, line), StrokeKind::Inside);
        if let Some(part) = part {
            let done = rect.with_max_x(rect.min.x + (rect.width() * part.min(1.0)).round());
            let painter = painter.with_clip_rect(painter.clip_rect().intersect(done));
            painter.rect(rect, radius, s.accent_soft, Stroke::new(1.0, line), StrokeKind::Inside);
        }
        self.contents(painter, rect.shrink2(egui::vec2(self.padding + 1.0, 1.0)), &paint);
        if self.enabled && !matches!(self.look, Look::Flat | Look::Plain) {
            glow(ui, id, rect, radius, response.hovered(), pressed);
        }
        if !self.tip.is_empty() {
            tip(ui, &response, self.tip);
        }
        response
    }

    fn contents(&self, painter: &Painter, inner: Rect, paint: &Paint) {
        let icon = if self.icon.is_some() { icons::SIZE + 4.0 } else { 0.0 };
        if self.text.is_empty() {
            if let Some(icon) = self.icon {
                let at = inner.center() - egui::Vec2::splat(icons::SIZE / 2.0);
                icon.paint(painter, at, icons::SIZE, paint.icon);
            }
            return;
        }
        let words = shown(self.text);
        let room = inner.width() - icon;
        let lines: Vec<String> = verbatim(|| {
            words.split('\n').map(|line| text::shorten(painter, line, self.font, room, self.elide)).collect()
        });
        let width = verbatim(|| lines.iter().map(|line| text::width(painter, line, self.font)).fold(0.0, f32::max));
        let left = match self.align {
            Align::Center => inner.min.x + ((inner.width() - width - icon) / 2.0).max(0.0),
            _ => inner.min.x,
        };
        if let Some(icon) = self.icon {
            let at = pos2(left, inner.center().y - icons::SIZE / 2.0);
            icon.paint(painter, at, icons::SIZE, paint.icon);
        }
        let height = self.font.line_height();
        let others = lines.len() as f32 - 1.0;
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(inner.expand2(egui::vec2(2.0, 0.0))));
        for (index, line) in lines.iter().enumerate() {
            let middle = inner.height() + (2.0 * index as f32 - others) * height;
            let rect = area(left + icon, inner.min.y, width, middle);
            text::finished(&painter, rect, Align2::LEFT_CENTER, line, self.font, paint.text);
        }
    }
}

/// Brightens a button while the mouse is over it or presses it.
fn glow(ui: &Ui, id: Id, rect: Rect, radius: f32, hovered: bool, pressed: bool) {
    if motion(ui.ctx()) == Motion::Off {
        return;
    }
    let on = |state: bool| if state { 1.0 } else { 0.0 };
    let hover = animate(ui, id.with("hover"), on(hovered), 0.13);
    let press = animate(ui, id.with("press"), on(pressed), 0.08);
    let alpha = (14.0 * hover + 22.0 * press).round() as u8;
    if alpha > 0 {
        let [r, g, b, _] = style().text.to_array();
        ui.painter().rect_filled(rect, radius, Color32::from_rgba_unmultiplied(r, g, b, alpha));
    }
}

/// A button with a second part that opens a menu.
pub struct SplitButton<'a> {
    pub text: &'a str,
    pub icon: Icon,
    pub primary: bool,
    pub tip: &'a str,
}

/// What was clicked. For the menu part, where its menu belongs.
pub struct SplitResponse {
    pub clicked: bool,
    pub menu: Option<Pos2>,
}

impl SplitButton<'_> {
    pub fn show(self, ui: &mut Ui, rect: Rect) -> SplitResponse {
        const MENU: f32 = 24.0;
        let id = ui.scope_id().with(("split", self.text));
        let main = Rect::from_min_max(rect.min, pos2(rect.max.x - MENU, rect.max.y));
        let side = Rect::from_min_max(pos2(rect.max.x - MENU, rect.min.y), rect.max);
        let main_response = ui.interact(main, id, Sense::click());
        let side_response = ui.interact(side, id.with("menu"), Sense::click());
        let hovered = main_response.hovered() || side_response.hovered();
        let pressed =
            main_response.is_pointer_button_down_on() || side_response.is_pointer_button_down_on();
        let s = style();
        // The most important one is as round as possible and has the color of the theme.
        let look = match self.primary {
            true if s.modern => Look::Accent,
            true => Look::Primary,
            false => Look::Normal,
        };
        let radius = if self.primary && s.modern { rect.height() / 2.0 } else { s.corner(rect.height()) };
        let paint = look.paint(&s, hovered, pressed, true);
        let painter = ui.painter();
        painter.rect(rect, radius, paint.fill, Stroke::new(1.0, paint.line), StrokeKind::Inside);
        let divider = if look == Look::Accent { paint.text.gamma_multiply(0.25) } else { s.line };
        painter.rect_filled(area(side.min.x, rect.min.y + 1.0, 1.0, rect.height() - 2.0), 0.0, divider);
        chevron(painter, side.center() + egui::vec2(0.0, 0.5), paint.text);

        let font = Font { weight: if self.primary { Weight::Bold } else { Weight::Regular }, size: 12.0 };
        let inner = Rect::from_min_max(pos2(rect.min.x + 9.0, rect.min.y), pos2(rect.max.x - 29.0, rect.max.y));
        self.icon.paint(
            painter,
            pos2(inner.min.x + 2.0, inner.center().y - icons::SIZE / 2.0),
            icons::SIZE,
            if look == Look::Accent { paint.text } else { paint.icon },
        );
        let label = Rect::from_min_max(pos2(inner.min.x + 20.0, inner.min.y), inner.max);
        // Translations can be longer. A little smaller is easier to read than a text with a gap.
        let sizes = [12.0, 11.5, 11.0, 10.5, 10.0].map(|size| Font { size, ..font });
        let fitting = sizes.into_iter().find(|font| text::width(painter, self.text, *font) <= label.width());
        let font = fitting.unwrap_or(font);
        text::elided(painter, label, Align2::LEFT_CENTER, self.text, font, paint.text, Elide::Middle);
        glow(ui, id, rect, radius, hovered, pressed);
        if !self.tip.is_empty() {
            tip(ui, &main_response, self.tip);
        }
        SplitResponse {
            clicked: main_response.clicked(),
            menu: side_response.clicked().then_some(rect.left_bottom()),
        }
    }
}

/// The small "v" that announces a menu.
pub(super) fn chevron(painter: &Painter, center: Pos2, color: Color32) {
    let points = [
        pos2(center.x - 3.5, center.y - 2.0),
        pos2(center.x, center.y + 1.5),
        pos2(center.x + 3.5, center.y - 2.0),
    ];
    painter.add(Shape::line(points.to_vec(), Stroke::new(1.1, color)));
}
