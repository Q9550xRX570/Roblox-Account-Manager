//! The settings of Roblox itself.

use egui::{Align2, Color32, Rect, pos2};

use super::form::Form;
use crate::features::roblox_settings::{Setting, State};
use crate::platform::files::FileRequest;
use crate::ui::app::{App, Core};
use crate::ui::style::style;
use crate::ui::text::{self, Elide};
use crate::ui::widgets::{
    FIELD_FONT, ListBox, SCROLL_BAR, Selection, area, button, check_box, clipped,
};

const ROW: f32 = 19.0;
const HEADER: f32 = 25.0;

#[derive(Default)]
pub struct Editor {
    state: State,
    /// The file that is changed.
    path: String,
    search: String,
    /// The setting that is selected in the table.
    selected: Option<String>,
    /// The type of the setting that was selected last and what is in its field.
    kind: String,
    value: String,
    /// The settings were loaded, or at least it was tried.
    opened: bool,
    /// Work that keeps everything else from being changed.
    busy: bool,
    /// Another file is opened.
    moving: bool,
}

impl Editor {
    pub fn new(core: &Core) -> Self {
        let path = core.roblox_settings.path().to_string_lossy().into_owned();
        Self {
            path,
            ..Self::default()
        }
    }

    pub fn is_open(&self) -> bool {
        self.opened
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn start(&mut self, moving: bool) {
        (self.busy, self.moving) = (true, moving);
    }

    pub fn finish(&mut self, path: String) {
        (self.busy, self.moving, self.path) = (false, false, path);
    }

    pub fn set(&mut self, state: State) {
        self.state = state;
        self.take_value();
    }

    fn setting(&self) -> Option<&Setting> {
        let key = self.selected.as_ref()?;
        self.state
            .settings
            .iter()
            .find(|setting| setting.key == *key)
    }

    /// Shows the saved value of the selected setting in its field.
    fn take_value(&mut self) {
        if let Some((kind, value)) = self
            .setting()
            .map(|setting| (setting.kind.clone(), setting.value.clone()))
        {
            (self.kind, self.value) = (kind, value);
        }
    }

    /// Uses the result of a change, or forgets what was typed.
    pub fn changed(&mut self, key: &str, value: Option<String>) {
        if let Some(setting) = self
            .state
            .settings
            .iter_mut()
            .find(|setting| setting.key == key)
            && let Some(value) = value
        {
            setting.value = value;
        }
        self.take_value();
    }

    pub fn set_auto_apply(&mut self, on: bool) {
        self.state.auto_apply = on;
    }

    /// The settings that match the search.
    fn found(&self) -> Vec<&Setting> {
        let search = self.search.trim().to_lowercase();
        let matches = |setting: &&Setting| {
            format!("{} {} {}", setting.key, setting.kind, setting.value)
                .to_lowercase()
                .contains(&search)
        };
        self.state.settings.iter().filter(matches).collect()
    }

    pub fn show(&mut self, form: &mut Form) {
        if !self.opened {
            self.opened = true;
            form.core.act(|app| app.load_roblox_settings());
        }
        form.section("ROBLOX SETTINGS");
        form.about("Close Roblox before applying changes so it does not overwrite them.");
        let hint = "Defaults to Roblox's GlobalBasicSettings_13.xml in Local AppData.\n\
            Browse for a custom Roblox settings XML file.";
        let row = form.named_row("Path", hint);
        let browse = button("Browse File").width(form.ui.painter());
        let (field, browse) = Form::split(row, browse);
        let mut path = self.path.clone();
        form.field(field, "settings path", &mut path, |field| {
            field
                .placeholder("Default Roblox settings location")
                .read_only()
                .tip(&self.path)
        });
        if form
            .button_at(browse, "Browse File", |button| button.enabled(!self.busy))
            .clicked()
        {
            let request = FileRequest::open("Select Roblox Settings XML")
                .filter("XML files", &["xml"])
                .filter("All files", &["*"])
                .start_in(
                    std::path::Path::new(&self.path)
                        .parent()
                        .unwrap_or(std::path::Path::new("")),
                );
            form.core
                .choose_file(request, |app, path| app.set_roblox_settings_file(path));
        }

        let row = form.row(34.0);
        form.field(row, "settings search", &mut self.search, |field| {
            field.placeholder("Search Roblox settings...")
        });
        let row = form.row(200.0);
        self.table(form, row.shrink(2.0));
        self.details(form);

        let row = form.inner_row(32.0);
        let width = |caption: &str| button(caption).width(form.ui.painter());
        let (reload, apply) = (width("Reload from Roblox"), width("Apply to Roblox"));
        let place = row.with_max_x(row.min.x + reload);
        if form
            .button_at(place, "Reload from Roblox", |button| {
                button.enabled(!self.busy)
            })
            .clicked()
        {
            form.core.act(App::reload_roblox_settings);
        }
        let pending = self.state.settings.iter().any(Setting::is_pending) && !self.busy;
        let place = row.with_min_x(row.max.x - apply);
        if form
            .button_at(place, "Apply to Roblox", |button| button.enabled(pending))
            .clicked()
        {
            form.core.act(App::apply_roblox_settings);
        }
        let enabled = !self.busy && !self.state.settings.is_empty();
        if let Some(on) = form.check_box("Auto Apply Settings", self.state.auto_apply, enabled, "")
        {
            form.core.act(move |app| app.set_roblox_auto_apply(on));
        }
    }

    fn table(&mut self, form: &mut Form, rect: Rect) {
        let s = style();
        let ui = &mut *form.ui;
        let painter = ui.painter().clone();
        let found = self.found();
        let selected = found
            .iter()
            .position(|setting| Some(&setting.key) == self.selected.as_ref());
        let selected = selected.or((!found.is_empty()).then_some(0));

        let cell = |text: &str| text::width(&painter, text, FIELD_FONT).ceil() + 6.0;
        let kinds = found
            .iter()
            .map(|setting| cell(&setting.kind))
            .fold(cell("Type") + 6.0, f32::max);
        let part = ((rect.width() - kinds) / 2.0).floor();
        let columns = [
            (0.0, part),
            (part, kinds),
            (part + kinds, rect.width() - part - kinds),
        ];
        for ((left, width), title) in columns.into_iter().zip(["Setting", "Type", "Value"]) {
            let place = area(rect.min.x + left + 4.0, rect.min.y, width, HEADER);
            text::label(
                &painter,
                place,
                Align2::LEFT_CENTER,
                title,
                FIELD_FONT,
                s.text,
            );
        }
        let rows = Rect::from_min_max(pos2(rect.min.x, rect.min.y + HEADER), rect.max);
        if found.is_empty() {
            if !self.state.settings.is_empty() {
                let place = area(rows.min.x + 3.0, rows.min.y, rows.width(), ROW);
                text::label(
                    &painter,
                    place,
                    Align2::LEFT_CENTER,
                    "No settings found",
                    FIELD_FONT,
                    s.text,
                );
            }
            self.selected = None;
            return;
        }
        let mut selection = Selection::single();
        if let Some(row) = selected {
            selection.select(row);
        }
        let list = ListBox {
            height: ROW,
            count: found.len(),
            selection: &mut selection,
        };
        // The table has no scroll bar, so the room for it is outside.
        let wide = if found.len() as f32 * ROW > rows.height() {
            rows.max.x + SCROLL_BAR
        } else {
            rows.max.x
        };
        clipped(ui, "roblox settings", rows, |ui| {
            list.show(
                ui,
                "roblox settings",
                rows.with_max_x(wide),
                |ui, index, row, selected| {
                    let fill = if selected {
                        s.select
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(row, 0.0, fill);
                    let setting = found[index];
                    let name = if setting.is_pending() {
                        format!("{} *", setting.key)
                    } else {
                        setting.key.clone()
                    };
                    for ((left, width), text) in
                        columns
                            .into_iter()
                            .zip([&name, &setting.kind, &setting.value])
                    {
                        let place = area(row.min.x + left + 3.0, row.min.y, width - 6.0, ROW);
                        text::elided(
                            ui.painter(),
                            place,
                            Align2::LEFT_CENTER,
                            text,
                            FIELD_FONT,
                            s.text,
                            Elide::Right,
                        );
                    }
                },
            )
        });
        let key = selection.one().map(|row| found[row].key.clone());
        if key != self.selected {
            self.selected = key;
            self.take_value();
        }
    }

    /// The selected setting and its value.
    fn details(&mut self, form: &mut Form) {
        let muted = style().muted;
        let setting = self.setting().cloned();
        let state = match &setting {
            _ if self.moving => "Loading location...",
            Some(setting) if setting.is_pending() => "Pending",
            _ => "Ready",
        };
        let (key, kind) = setting
            .as_ref()
            .map_or(("None", "None"), |setting| (&setting.key, &setting.kind));
        for (caption, value) in [("Selected Setting", key), ("Type", kind), ("State", state)] {
            let row = form.inner_row(17.0);
            let place = Self::behind(form, row, caption);
            text::elided(
                form.ui.painter(),
                place,
                Align2::LEFT_CENTER,
                value,
                FIELD_FONT,
                muted,
                Elide::Right,
            );
        }
        let row = form.inner_row(34.0);
        let place = Self::behind(form, row, "Value");
        let enabled = setting.is_some() && !self.busy;
        let mut new = None;
        if self.kind == "bool" {
            let mut on = self.value.trim().eq_ignore_ascii_case("true");
            let caption = if on { "true" } else { "false" };
            if check_box(form.ui, place, caption, &mut on, enabled, "") {
                new = Some(on.to_string());
            }
        } else {
            let salt = format!("value of {key}");
            let field = form.field(place, &salt, &mut self.value, |field| {
                field.enabled(enabled)
            });
            if field.lost_focus() {
                new = Some(self.value.clone());
            }
        }
        if let (Some(setting), Some(value)) = (setting, new)
            && value != setting.value
        {
            form.core
                .act(move |app| app.change_roblox_setting(&setting.key, &value));
        }
    }

    /// Paints a name and returns the room behind it.
    fn behind(form: &mut Form, row: Rect, caption: &str) -> Rect {
        let name = form.caption(row, caption, "");
        row.with_min_x(row.min.x + name.width().ceil() + 6.0)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::Settings;
    use crate::platform::fake::World;
    use crate::ui::pages::settings::Section;
    use crate::ui::pages::settings::testing::{at, stage};
    use crate::ui::window::WindowKey;

    #[test]
    fn values_are_typed_and_applied() {
        let folder = tempfile::tempdir().unwrap();
        let _world = World::new(folder.path());
        let file = folder.path().join("roblox.xml");
        let text = "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties>\
            <int name=\"FramerateCap\">60</int><bool name=\"Fullscreen\">true</bool></Properties></Item></roblox>";
        fs::write(&file, text).unwrap();
        Settings::new(folder.path())
            .save("roblox_settings_path", file.to_string_lossy())
            .unwrap();
        let mut stage = stage(folder.path(), Section::Roblox);
        let is_idle = |app: &App| {
            app.pages.settings.roblox.editor.is_open() && !app.pages.settings.roblox.editor.busy
        };
        assert!(stage.wait(is_idle));
        let (value, search, apply) = (at(200.0, 1161.0), at(100.0, 846.0), at(280.0, 1200.0));

        stage.click(apply);
        assert!(is_idle(&stage.app));
        stage.write(value, "144");
        stage.click(search);
        assert!(
            stage
                .app
                .pages
                .settings
                .roblox
                .editor
                .setting()
                .unwrap()
                .is_pending()
        );
        stage.click(at(100.0, 896.0 + 19.0 * 1.5));
        assert_eq!(
            stage.app.pages.settings.roblox.editor.selected.as_deref(),
            Some("Fullscreen")
        );
        stage.click(at(82.0, 1161.0));
        stage.click(apply);
        assert!(stage.wait(is_idle));
        let changed = text.replace("60", "144").replace("true", "false");
        assert_eq!(fs::read_to_string(&file).unwrap(), changed);

        // A wrong value is not kept.
        stage.write(search, "cap");
        assert_eq!(
            stage.app.pages.settings.roblox.editor.selected.as_deref(),
            Some("FramerateCap")
        );
        stage.write(value, "fast");
        assert_eq!(stage.dialog(), WindowKey::Main);
        stage.click(search);
        assert_ne!(stage.dialog(), WindowKey::Main);
        assert_eq!(stage.app.pages.settings.roblox.editor.value, "144");

        // Leaving the section also ends the input.
        stage.write(value, "90");
        stage.click((230.0, 32.0 + 30.0 + 17.0));
        let state = stage.app.core.roblox_settings.load().unwrap();
        assert_eq!(state.settings[0].value, "90");
    }
}
