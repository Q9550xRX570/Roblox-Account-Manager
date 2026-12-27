//! How Roblox is started, its windows and its files.

use super::form::{Form, Number};
use super::roblox_editor::Editor;
use crate::features::{grid, roblox_downloader};
use crate::platform::files::FileRequest;
use crate::platform::keys::Shortcut;
use crate::ui::app::{App, Core};
use crate::ui::recorder::KeyInput;
use crate::ui::text::text_width;
use crate::ui::widgets::{FIELD_FONT, Look, area, button, radio_row};

/// The name of the recording of keys for the window grid.
const RECORDING: &str = "window grid";
const LAUNCHER: &str = "roblox_launcher";
const LAUNCHER_PATH: &str = "custom_roblox_launcher_path";
const RENAME: &str = "rename_roblox_windows";
const MODE: &str = "rename_roblox_windows_mode";
const CUSTOM_DOWNLOAD: &str = "roblox_downloader_customizations";
const VERSION: &str = "roblox_downloader_version";
const LOCATION: &str = "roblox_downloader_location";

/// The names in the settings, on the page, and what they mean.
const LAUNCHERS: [(&str, &str, &str); 6] = [
    (
        "default",
        "Automatic (roblox://)",
        "Launch via the standard roblox:// URI protocol (roblox-player).",
    ),
    (
        "bloxstrap",
        "Bloxstrap",
        "Launch using Bloxstrap, an open-source Roblox bootstrapper with extra features.",
    ),
    (
        "fishstrap",
        "Fishstrap",
        "Launch using Fishstrap, a Bloxstrap fork.",
    ),
    ("froststrap", "Froststrap", "Launch using Froststrap."),
    (
        "client",
        "Roblox Client (direct .exe)",
        "Directly invoke the RobloxPlayerBeta.exe.",
    ),
    (
        "custom",
        "Custom",
        "Specify a custom executable path to use as the launcher.",
    ),
];

pub struct Roblox {
    pub launcher_path: String,
    /// The version to download.
    pub version: String,
    /// Where it is downloaded to.
    pub location: String,
    /// How far the download is in percent, and what it does.
    pub download: Option<(u8, String)>,
    /// The keys for the window grid are recorded.
    recording: bool,
    /// The key that was pressed and the whole combination. Used when the key is released.
    pressed: Option<(String, String)>,
    pub editor: Editor,
}

/// What is saved for pressed keys, for example `Ctrl+Shift+A`.
fn keys_of(input: &KeyInput) -> Option<String> {
    let key = Shortcut::name_of(&input.name)?;
    let held = [
        (input.win, "Meta+"),
        (input.ctrl, "Ctrl+"),
        (input.alt, "Alt+"),
        (input.shift, "Shift+"),
    ];
    let held: String = held
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| name)
        .collect();
    Some(held + &key)
}

impl Roblox {
    pub fn new(core: &Core) -> Self {
        let text = |key: &str, default: String| {
            Some(core.settings.text(key))
                .filter(|text| !text.is_empty())
                .unwrap_or(default)
        };
        Self {
            launcher_path: core.settings.text(LAUNCHER_PATH),
            version: text(VERSION, "LIVE".into()),
            location: text(
                LOCATION,
                roblox_downloader::default_folder()
                    .to_string_lossy()
                    .into_owned(),
            ),
            download: None,
            recording: false,
            pressed: None,
            editor: Editor::new(core),
        }
    }

    pub fn show(&mut self, form: &mut Form) {
        self.launcher(form);
        self.windows(form);
        self.grid(form);

        form.section("FIXES");
        let hint = "Moves RobloxPlayerInstaller.exe out of each Roblox version folder\n\
            on launch to stop the installer popup, then restores it on exit.";
        if let Some(on) = form.setting("roblox_installer_fix", false, "Roblox Installer Fix", hint)
        {
            form.core.act(move |app| app.set_installer_fix(on));
        }

        form.section("RAM OPTIMIZATION");
        let hint = "Periodically trim Roblox working-set memory to reduce RAM usage.\n\
            May causes crash when using this feature, use with caution.";
        if form
            .setting(
                "optimize_roblox_ram",
                false,
                "Boost Roblox RAM Limit (May Cause Crash)",
                hint,
            )
            .is_some()
        {
            form.core.act(|app| app.update_ram_boost());
        }
        form.number(Number {
            key: "optimize_roblox_ram_limit_mb",
            caption: "Low RAM Limit (MB)",
            hint: "Target memory limit per Roblox process in megabytes.\n\
                Processes using more than this will have their working set trimmed.",
            default: 750.0,
            range: 100.0..=8192.0,
            suffix: " MB",
            width: 90.0,
            indent: super::form::INDENT,
            enabled: form.core.settings.flag("optimize_roblox_ram", false),
            ..Number::default()
        });

        self.downloader(form);
        self.editor.show(form);
    }

    fn launcher(&mut self, form: &mut Form) {
        form.section("LAUNCHER");
        form.about("Choose how Roblox is launched when you join a game.");
        let saved = form.core.settings.text(LAUNCHER);
        let current = LAUNCHERS
            .iter()
            .position(|(key, ..)| *key == saved)
            .unwrap_or(0);
        for (index, (key, caption, hint)) in LAUNCHERS.into_iter().enumerate() {
            if form.option(caption, index == current, hint) {
                form.core.save_setting(LAUNCHER, key);
            }
        }
        let custom = LAUNCHERS[current].0 == "custom";
        let row = form.inner_row(34.0);
        let (field, browse) = Form::split(row, 60.0);
        form.text_setting(
            field,
            LAUNCHER_PATH,
            &mut self.launcher_path,
            "Path to launcher .exe ...",
            custom,
        );
        if form
            .button_at(browse, "Browse", |button| {
                button.id("launcher").enabled(custom)
            })
            .clicked()
        {
            let request = FileRequest::open("Select Launcher")
                .filter("Executables", &["exe"])
                .filter("All files", &["*"]);
            form.core.choose_file(request, |app, path| {
                let path = path.to_string_lossy().into_owned();
                app.core.save_setting(LAUNCHER_PATH, path.as_str());
                app.pages.settings.roblox.launcher_path = path;
            });
        }
    }

    fn windows(&mut self, form: &mut Form) {
        form.section("WINDOWS");
        let hint = "Set each Roblox window's title bar to the account username or saved note.";
        if form
            .setting(RENAME, false, "Rename Roblox to", hint)
            .is_some()
        {
            form.core.act(|app| app.update_renamer());
        }
        let on = form.core.settings.flag(RENAME, false);
        let row = form.inner_row(17.0);
        form.caption(row, "Mode:", "");
        let left = row.min.x + text_width(form.ui.ctx(), "Mode:", FIELD_FONT).ceil() + 6.0;
        let modes = [("Username", on, ""), ("Note", on, "")];
        let current = usize::from(form.core.settings.text(MODE) == "note");
        if let Some(mode) = radio_row(form.ui, row.with_min_x(left), &modes, current, 6.0) {
            form.core.save_setting(MODE, ["username", "note"][mode]);
        }
        let hint = "Show online status and local Roblox RAM and CPU usage.\n\
            Scans saved accounts every 5 seconds without using the Roblox API.";
        if let Some(on) = form.setting(
            "presence_indicator",
            false,
            "Account Activity Monitor",
            hint,
        ) {
            form.core.act(move |app| app.set_activity_monitor(on));
        }
    }

    fn grid(&mut self, form: &mut Form) {
        form.section("WINDOW GRID");
        let hint = "Register a global keybind that arranges every visible Roblox window\n\
            into an equal grid on the monitor under your cursor.";
        if let Some(on) = form.setting(grid::ENABLED, false, "Enable Window Grid Keybind", hint) {
            form.core.act(move |app| app.set_window_grid(on));
        }
        let row = form.inner_row(32.0);
        form.caption(
            row,
            "Keybind",
            "Click the button, press a shortcut, then release its main key.",
        );
        let place = area(row.max.x - 150.0, row.min.y, 150.0, row.height());

        let left = form.ui.input(|input| {
            input.pointer.any_pressed()
                && !input
                    .pointer
                    .interact_pos()
                    .is_some_and(|at| place.contains(at))
        });
        if left {
            form.core.recorder.stop(RECORDING);
        }
        if self.recording && !form.core.recorder.is_on(RECORDING) {
            // Nothing was picked, the last keys work again.
            (self.recording, self.pressed) = (false, None);
            form.core.act(|app| app.update_grid_keys(false));
        }
        let keys = grid::keys(&form.core.settings);
        let caption = match (self.recording, &self.pressed) {
            (true, Some(_)) => "Release to assign",
            (true, None) => "Recording...",
            (false, _) => &keys,
        };
        let on = form.core.settings.flag(grid::ENABLED, false);
        let hint = format!(
            "Click to record a global keybind. Press Escape to cancel.\nDefault: {}",
            grid::DEFAULT_KEYS
        );
        let clicked = form
            .button_at(place, caption, |button| {
                button.id("grid keys").enabled(on).tip(&hint)
            })
            .clicked();
        if clicked && !self.recording {
            self.recording = true;
            form.core.act(App::release_grid_keys);
            form.core
                .recorder
                .start(RECORDING, form.core.window(), |app, input| {
                    let page = &mut app.pages.settings.roblox;
                    if !input.pressed {
                        let Some((_, keys)) = page.pressed.take_if(|(key, _)| *key == input.name)
                        else {
                            return true;
                        };
                        page.recording = false;
                        app.set_grid_keys(&keys);
                        return false;
                    }
                    if input.name != "esc"
                        && let Some(keys) = keys_of(input)
                    {
                        page.pressed = Some((input.name.clone(), keys));
                    }
                    input.name != "esc"
                });
        }
    }

    fn downloader(&mut self, form: &mut Form) {
        form.section("ROBLOX DOWNLOADER");
        form.about("Download a Windows Roblox Player deployment directly from Roblox.");
        let idle = self.download.is_none();
        let hint = "Enable a custom Roblox version hash and download location.\n\
            When disabled, the latest LIVE version is downloaded to Roblox's default Versions folder.";
        let custom = form.core.settings.flag(CUSTOM_DOWNLOAD, false);
        if let Some(on) = form.check_box("Enable Customizations", custom, idle, hint) {
            form.core.save_setting(CUSTOM_DOWNLOAD, on);
        }
        let enabled = custom && idle;
        let hint =
            "Use LIVE for the latest WindowsPlayer version,\nor enter a specific version hash.";
        let row = form.named_row("Version", hint);
        form.text_setting(row, VERSION, &mut self.version, "LIVE", enabled);

        let row = form.named_row(
            "Location Path",
            "Folder that will contain the downloaded version folder.",
        );
        let browse = button("Browse Folder").width(form.ui.painter());
        let (field, browse) = Form::split(row, browse);
        let default = roblox_downloader::default_folder()
            .to_string_lossy()
            .into_owned();
        form.text_setting(field, LOCATION, &mut self.location, &default, enabled);
        if form
            .button_at(browse, "Browse Folder", |button| button.enabled(enabled))
            .clicked()
        {
            let folder = if self.location.trim().is_empty() {
                &default
            } else {
                self.location.trim()
            };
            let request = FileRequest::folder("Select Roblox Versions Folder").start_in(folder);
            form.core.choose_file(request, |app, path| {
                let path = path.to_string_lossy().into_owned();
                app.core.save_setting(LOCATION, path.as_str());
                app.pages.settings.roblox.location = path;
            });
        }

        let row = form.row(32.0);
        let button = |caption| {
            button(caption)
                .id("download roblox")
                .look(Look::Normal)
                .radius(0.0)
        };
        if let Some((percent, task)) = &self.download {
            let caption = format!("{percent}%");
            button(&caption)
                .enabled(false)
                .progress(f32::from(*percent) / 100.0)
                .tip(task)
                .show(form.ui, row);
        } else {
            let hint = "Download and extract the selected WindowsPlayer deployment.";
            if button("Download Latest Roblox")
                .tip(hint)
                .show(form.ui, row)
                .clicked()
            {
                form.core.act(App::download_roblox);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Settings;
    use crate::platform::fake::World;
    use crate::ui::host::Shell;
    use crate::ui::pages::settings::Section;
    use crate::ui::pages::settings::testing::{at, stage};
    use crate::ui::window::{WindowKey, WindowNews};

    #[test]
    fn combinations_are_written_like_in_the_original() {
        let press = |name: &str| KeyInput {
            name: name.into(),
            pressed: true,
            ..KeyInput::default()
        };
        let all = KeyInput {
            ctrl: true,
            shift: true,
            alt: true,
            win: true,
            ..press("a")
        };
        assert_eq!(keys_of(&all).as_deref(), Some("Meta+Ctrl+Alt+Shift+A"));
        assert_eq!(keys_of(&press("f5")).as_deref(), Some("F5"));
        assert_eq!(
            keys_of(&KeyInput {
                ctrl: true,
                ..press("ctrl")
            }),
            None
        );
        let keys = keys_of(&KeyInput {
            ctrl: true,
            ..press("pgup")
        })
        .unwrap();
        assert!(Shortcut::from_text(&keys).is_some());
    }

    #[test]
    fn keys_for_the_grid_are_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        Settings::new(folder.path())
            .save(grid::ENABLED, true)
            .unwrap();
        let mut stage = stage(folder.path(), Section::Roblox);
        stage.app.update_grid_keys(false);
        let keys = |text: &str| vec![Shortcut::from_text(text).unwrap()];
        assert_eq!(world.shortcuts(), keys("Ctrl+Shift+A"));

        let button = at(240.0, 382.0);
        stage.click(button);
        assert_eq!(world.shortcuts(), []);
        let ctrl = |name: &str, pressed| KeyInput {
            name: name.into(),
            pressed,
            ctrl: true,
            ..KeyInput::default()
        };
        for input in [ctrl("ctrl", true), ctrl("f2", true), ctrl("ctrl", false)] {
            assert!(stage.app.key(WindowKey::Main, &input));
        }
        stage.settle();
        assert_eq!(world.shortcuts(), []);
        assert!(stage.app.key(WindowKey::Main, &ctrl("f2", false)));
        assert!(!stage.app.key(WindowKey::Main, &ctrl("f3", true)));
        assert_eq!(world.shortcuts(), keys("Ctrl+F2"));
        assert_eq!(stage.app.core.settings.text(grid::KEYS), "Ctrl+F2");

        // Every way to cancel makes the last keys work again.
        for way in 0..3 {
            stage.click(button);
            assert_eq!(world.shortcuts(), []);
            assert!(stage.app.key(WindowKey::Main, &ctrl("f4", true)));
            match way {
                0 => assert!(stage.app.key(WindowKey::Main, &ctrl("esc", true))),
                1 => stage.click(at(20.0, 5.0)),
                _ => stage.app.news(WindowKey::Main, WindowNews::Focused(false)),
            }
            stage.settle();
            assert_eq!(world.shortcuts(), keys("Ctrl+F2"), "{way}");
            assert!(!stage.app.key(WindowKey::Main, &ctrl("f4", false)));
        }

        // The keys are used by another program.
        let other = grid::register("Ctrl+F6").unwrap();
        stage.app.set_grid_keys("Ctrl+F6");
        assert_eq!(world.shortcuts(), keys("Ctrl+F6"));
        assert!(!stage.app.core.settings.flag(grid::ENABLED, true));
        stage.settle();
        assert_ne!(stage.dialog(), WindowKey::Main);
        drop(other);
    }
}
