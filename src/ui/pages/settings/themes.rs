//! The Themes section: chooses, edits and shares themes.

use std::path::Path;

use egui::{Align2, Rect, Ui, pos2, vec2};

use crate::core::language::shown;
use crate::platform::files::FileRequest;
use crate::theme::media::ENDINGS;
use crate::theme::{Background, Import, Rgb, Role, Theme};
use crate::ui::app::{App, Core};
use crate::ui::dialogs::{ColorPicker, Message};
use crate::ui::fonts::Font;
use crate::ui::pages::form::{self, CARD_GAP, Form, GAP, SIDE, TOP};
use crate::ui::pages::modern;
use crate::ui::style::style;
use crate::ui::text;
use crate::ui::widgets::{Look, SCROLL_BAR, Scroll, area, button, clipped, combo, pointer_over, share, slider};

const BASIC: [Role; 9] =
    [Role::Accent, Role::Bg, Role::Panel, Role::Input, Role::Text, Role::Muted, Role::Line, Role::Select, Role::Note];
const PREVIEW: [Role; Role::COUNT] = [
    Role::Text,
    Role::Muted,
    Role::Note,
    Role::Accent,
    Role::OnAccent,
    Role::Bg,
    Role::Panel,
    Role::Input,
    Role::Line,
    Role::Select,
    Role::Hover,
    Role::Pressed,
    Role::Raised,
    Role::AccentHover,
    Role::AccentPressed,
    Role::AccentBright,
    Role::AccentSoft,
    Role::AccentText,
    Role::AccentDeep,
];
/// Height of a color with its name in the preview.
const SAMPLE: f32 = 36.0;

pub struct Themes {
    /// The saved theme the changes started from.
    pub(crate) baseline: Theme,
    pub(crate) draft: Theme,
    /// The draft has to be saved even if it looks like the saved theme.
    pub(crate) is_new: bool,
    pub(crate) import: Option<Import>,
    pub(crate) busy: bool,
    /// IDs and names.
    themes: Vec<(String, String)>,
    advanced: bool,
    height: f32,
}

impl Themes {
    pub fn new(core: &Core) -> Self {
        let theme = core.appearance.theme().clone();
        let mut page = Self {
            draft: theme.clone(),
            baseline: theme,
            is_new: false,
            import: None,
            busy: false,
            themes: Vec::new(),
            advanced: false,
            height: 0.0,
        };
        page.reload(core);
        page
    }

    pub fn reload(&mut self, core: &Core) {
        let themes = core.appearance.library.themes();
        self.themes = themes.into_iter().map(|theme| (theme.id, theme.name)).collect();
    }

    pub fn is_changed(&self) -> bool {
        self.is_new || self.draft != self.baseline
    }

    /// Makes a saved theme the one that is edited.
    pub(crate) fn adopt(&mut self, theme: &Theme) {
        self.baseline = theme.clone();
        self.draft = theme.clone();
        self.is_new = false;
    }

    /// Changes the draft and shows it at once.
    pub fn edit(&mut self, core: &mut Core, change: impl FnOnce(&mut Theme)) {
        if self.busy {
            return;
        }
        let mut draft = self.draft.clone();
        change(&mut draft);
        if draft == self.draft {
            return;
        }
        if draft.is_builtin() {
            draft.id.clear();
        }
        if !self.is_new {
            let restored = Theme { id: self.baseline.id.clone(), ..draft.clone() };
            if restored == self.baseline {
                draft = restored;
            }
        }
        match core.appearance.apply(&draft) {
            Ok(()) => self.draft = draft,
            Err(error) => core.open(Message::warning("Theme could not be updated", error.0)),
        }
    }

    pub fn show(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect) {
        let modern = style().modern;
        let is_ready = !self.busy;
        let is_saved = !self.baseline.id.is_empty() && !self.baseline.is_builtin();
        let mut form = Form::new(core, ui, rect.min, rect.width());
        form.wide_section("THEME LIBRARY");

        let mut row = form.row(32.0);
        if modern {
            row = self.save_buttons(&mut form, row);
        }
        let names: Vec<&str> = self.themes.iter().map(|(_, name)| name.as_str()).collect();
        let selected = self.themes.iter().position(|(id, _)| *id == self.baseline.id).unwrap_or(usize::MAX);
        if let Some(index) = combo(form.ui, "theme", row, &names, selected, form::font(), is_ready) {
            let id = self.themes[index].0.clone();
            form.core.act(move |app| app.select_theme(id));
        }

        let row = form.row(32.0);
        let actions: [(&str, bool, fn(&mut App)); 5] = [
            ("New", is_ready, App::new_theme),
            ("Rename", is_ready && is_saved, App::rename_theme),
            ("Delete", is_ready && is_saved, App::delete_theme),
            ("Import", is_ready, App::choose_theme_to_import),
            ("Export", is_ready, App::export_theme),
        ];
        let needs = actions.map(|(name, ..)| button(name).width(form.ui.painter()));
        let widths = share(&needs, form.width - 4.0 * GAP);
        let mut x = row.min.x;
        for ((name, enabled, action), width) in actions.into_iter().zip(widths) {
            let place = area(x.round(), row.min.y, (x + width).round() - x.round(), 32.0);
            if form.button_at(place, name, |button| button.enabled(enabled)).clicked() {
                form.core.act(action);
            }
            x += width + GAP;
        }

        if !modern {
            let row = form.row(32.0);
            self.save_buttons(&mut form, row);
            let status = if self.busy {
                "Working..."
            } else if self.is_changed() {
                "Unsaved changes"
            } else {
                "Saved"
            };
            text::label(form.ui.painter(), row, Align2::LEFT_CENTER, status, Font::regular(10.0), style().muted);
        }
        let issues = form.core.appearance.library.issues();
        if !issues.is_empty() {
            form.about(&issues.join("\n"));
        }

        let top = rect.min.y + form.finish();
        let view = if modern {
            modern::with_scroll_bar(rect.with_min_y(top + CARD_GAP))
        } else {
            let left = rect.min.x + SIDE;
            Rect::from_min_max(pos2(left, top - TOP + GAP), pos2(rect.max.x - SIDE, rect.max.y - TOP))
        };
        if view.height() > 0.0 {
            self.controls(core, ui, view, rect.width() >= 600.0);
        }
    }

    /// The buttons that keep or forget the changes, at the right end of a row. Returns
    /// what is left of it.
    fn save_buttons(&self, form: &mut Form, row: Rect) -> Rect {
        let enabled = !self.busy && self.is_changed();
        let save = button("Save theme").font(Font::semibold(11.0)).left().enabled(enabled);
        let save = save.look(match (enabled, style().modern) {
            (true, true) => Look::Accent,
            (true, false) => Look::Primary,
            (false, true) => Look::Clear,
            (false, false) => Look::Normal,
        });
        let place = row.with_min_x((row.max.x - save.width(form.ui.painter())).floor());
        if save.show(form.ui, place).clicked() {
            form.core.act(|app| app.save_theme(None, |_| {}));
        }
        let size = button("Revert changes").width(form.ui.painter()).ceil();
        let place = area(place.min.x - GAP - size, row.min.y, size, 32.0);
        if form.button_at(place, "Revert changes", |button| button.enabled(enabled)).clicked() {
            form.core.act(|app| {
                app.revert_theme();
            });
        }
        row.with_max_x(place.min.x - GAP)
    }

    /// The part below the buttons, which scrolls.
    fn controls(&mut self, core: &mut Core, ui: &mut Ui, rect: Rect, two_columns: bool) {
        let scroll = Scroll::vertical(ui, "theme editor", rect, self.height);
        let (view, origin) = (scroll.view, scroll.origin());
        let height = clipped(ui, "theme editor", view, |ui| {
            let width = if style().modern { rect.width() - SCROLL_BAR } else { view.width() };
            let mut form = Form::without_margins(core, ui, origin, width);
            self.preview(&mut form);
            self.background(&mut form);
            form.wide_section("COLORS");
            self.colors(&mut form, &BASIC, two_columns);
            if let Some(on) = form.check_box("Advanced interaction colors", self.advanced, !self.busy, "") {
                self.advanced = on;
            }
            if self.advanced {
                self.colors(&mut form, &Role::DERIVED, two_columns);
            }
            let ratio = self.draft.colors[Role::Text].contrast(self.draft.colors[Role::Panel]);
            let advice = if ratio < 4.5 { ". Below 4.5:1; consider adjusting Text or Surface." } else { "." };
            let words = format!("Text on surface: {ratio:.1}:1{advice}");
            let lines = text::wrap(form.ui.ctx(), &words, form::font(), form.width);
            let row = form.row(lines.len() as f32 * 17.0);
            text::paint_lines(form.ui, row.min.x, row.min.y, &lines, form::font(), style().muted);
            form.finish()
        });
        if height != self.height {
            self.height = height;
            ui.ctx().request_repaint();
        }
        scroll.finish(ui);
    }

    fn preview(&self, form: &mut Form) {
        form.wide_section("PREVIEW");
        let colors = &self.draft.colors;
        let columns = (form.width / 80.0).floor().clamp(1.0, 6.0) as usize;
        let row = form.row(PREVIEW.len().div_ceil(columns) as f32 * SAMPLE);
        let width = row.width() / columns as f32;
        for (index, role) in PREVIEW.into_iter().enumerate() {
            let at = row.min + vec2((index % columns) as f32 * width, (index / columns) as f32 * SAMPLE);
            let is_text = matches!(role, Role::Text | Role::Muted | Role::Note | Role::AccentText | Role::OnAccent);
            let back = match role {
                Role::OnAccent => Role::Accent,
                _ if is_text => Role::Bg,
                _ => role,
            };
            let front = match role {
                _ if is_text => role,
                Role::Accent | Role::AccentHover | Role::AccentPressed | Role::AccentBright | Role::AccentSoft => {
                    Role::OnAccent
                }
                _ => Role::Text,
            };
            let painter = form.ui.painter();
            let name = area(at.x, at.y, width - 8.0, 12.0);
            text::label(
                painter,
                name,
                Align2::LEFT_CENTER,
                role.label(),
                Font::regular(9.0),
                colors[Role::Muted].into(),
            );
            let sample = area(at.x, at.y + 14.0, width - 8.0, 18.0);
            painter.rect_filled(sample, style().corner(sample.height()), egui::Color32::from(colors[back]));
            text::label(painter, sample, Align2::CENTER_CENTER, "Text", Font::bold(11.0), colors[front].into());
            let cell = area(at.x, at.y, width, SAMPLE);
            if pointer_over(form.ui, cell) {
                let id = form.ui.scope_id().with(("sample", index));
                let response = form.ui.interact(cell, id, egui::Sense::hover());
                crate::ui::widgets::tip(form.ui, &response, &format!("{}: {}", shown(role.label()), colors[role]));
            }
        }
    }

    fn background(&mut self, form: &mut Form) {
        form.wide_section("BACKGROUND");
        let is_ready = !self.busy;
        let now = self.draft.background.clone();
        let mut new = now.clone();
        if let Some(on) = form.check_box("Enable background media", now.enabled, is_ready, "") {
            new.enabled = on;
        }

        let row = form.row(34.0);
        let (row, remove) = Form::split(row, button("Remove").width(form.ui.painter()).ceil());
        let (field, browse) = Form::split(row, button("Browse").width(form.ui.painter()).ceil());
        let mut name = Path::new(&now.path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let hint = if now.path.is_empty() { "No background media selected" } else { &now.path };
        form.field(field, "background", &mut name, |field| {
            field.placeholder("Image, GIF, or video").read_only().tip(hint)
        });
        if form.button_at(browse, "Browse", |button| button.enabled(is_ready)).clicked() {
            let request = FileRequest::open("Choose background media").filter("Background media", &ENDINGS);
            form.core.choose_file(request, |app, path| {
                let path = path.to_string_lossy().into_owned();
                app.edit_theme(|draft| {
                    draft.background.path = path;
                    draft.background.enabled = true;
                });
            });
        }
        if form.button_at(remove, "Remove", |button| button.enabled(is_ready)).clicked() {
            new = Background { enabled: false, path: String::new(), ..new };
        }
        let names = ["Blur", "Dim"];
        // The room for the English words, others can need more.
        let widths = names.map(|name| text::text_width(form.ui.ctx(), name, form::font()));
        let widest = widths.into_iter().fold(0.0, f32::max);
        let room = if widest > 32.0 { widest + 10.0 } else { 34.0 };
        for (name, value) in names.into_iter().zip([&mut new.blur, &mut new.dim]) {
            let row = form.row(17.0);
            let s = style();
            text::label(form.ui.painter(), row, Align2::LEFT_CENTER, name, form::font(), s.text);
            let line = area(row.min.x + room, row.min.y, row.width() - room - 38.0, 16.0);
            let mut amount = i32::from(*value);
            if slider(form.ui, name, line, &mut amount, 0..=100, 1) {
                *value = amount as u8;
            }
            let place = row.with_min_x(row.max.x - 32.0);
            text::label(form.ui.painter(), place, Align2::LEFT_CENTER, &format!("{value}%"), form::font(), s.text);
        }
        if new != now {
            self.edit(form.core, |draft| draft.background = new);
        }
    }

    fn colors(&mut self, form: &mut Form, roles: &[Role], two_columns: bool) {
        let is_ready = !self.busy;
        let columns = if two_columns { 2 } else { 1 };
        let reset = button("Reset").width(form.ui.painter()).ceil();
        for roles in roles.chunks(columns) {
            let row = form.row(32.0);
            let width = (row.width() - (columns - 1) as f32 * GAP) / columns as f32;
            for (column, role) in roles.iter().copied().enumerate() {
                let left = (row.min.x + column as f32 * (width + GAP)).round();
                let right = (row.min.x + column as f32 * (width + GAP) + width).round();
                let place = area(left, row.min.y, right - reset - GAP - left, 32.0);
                let color = self.draft.colors[role];
                let caption = format!("{}  {color}", shown(role.label()));
                if form
                    .button_at(place, &caption, |button| {
                        button.id(("color", role)).left().padding(26.0).enabled(is_ready)
                    })
                    .clicked()
                {
                    choose_color(form.core, role, color);
                }
                let square = area(left + 9.0, row.min.y + 9.0, 14.0, 14.0);
                form.ui.painter().rect_filled(square, style().corner(square.height()), egui::Color32::from(color));
                let place = area(right - reset, row.min.y, reset, 32.0);
                if form.button_at(place, "Reset", |button| button.id(("reset", role)).enabled(is_ready)).clicked() {
                    self.edit(form.core, |draft| draft.reset_color(role));
                }
            }
        }
    }
}

fn choose_color(core: &mut Core, role: Role, color: Rgb) {
    // Only the basic colors have names in the title, like in the original.
    let name = if role.is_derived() { role.name().to_lowercase() } else { role.label().to_owned() };
    core.open(ColorPicker::new(&format!("Choose {name}"), color, move |app, color| {
        app.edit_theme(|draft| draft.set_color(role, color));
    }));
}
