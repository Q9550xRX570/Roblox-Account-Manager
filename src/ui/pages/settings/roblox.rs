//! How Roblox is started, its windows and its files.

use super::roblox_editor::Editor;
use crate::features::client_list::GRAPHICS_SHOWN;
use crate::features::nearest::Prefer;
use crate::features::{grid, limits, nearest, same_server, server_ping};
use crate::platform::files::FileRequest;
use crate::platform::keys::Shortcut;
use crate::ui::app::{App, Core};
use crate::ui::pages::form::{self, Form, Number};
use crate::ui::recorder::KeyInput;
use crate::ui::text::text_width;
use crate::ui::widgets::{area, radio_row};

const GRAPHICS_TIP: &str = "The graphics quality of Roblox from 1 to 10, 0 is automatic.\n\
    Lower needs less memory on the graphics card.";

/// The name of the recording of keys for the window grid.
const RECORDING: &str = "window grid";
const LAUNCHER: &str = "roblox_launcher";
const LAUNCHER_PATH: &str = "custom_roblox_launcher_path";
const RENAME: &str = "rename_roblox_windows";
const MODE: &str = "rename_roblox_windows_mode";

/// The names in the settings, on the page, and what they mean.
const LAUNCHERS: [(&str, &str, &str); 6] = [
    ("default", "Automatic (roblox://)", "Launch via the standard roblox:// URI protocol (roblox-player)."),
    ("bloxstrap", "Bloxstrap", "Launch using Bloxstrap, an open-source Roblox bootstrapper with extra features."),
    ("fishstrap", "Fishstrap", "Launch using Fishstrap, a Bloxstrap fork."),
    ("froststrap", "Froststrap", "Launch using Froststrap."),
    ("client", "Roblox Client (direct .exe)", "Directly invoke the RobloxPlayerBeta.exe."),
    ("custom", "Custom", "Specify a custom executable path to use as the launcher."),
];

pub struct Roblox {
    pub launcher_path: String,
    /// The keys for the window grid are recorded.
    recording: bool,
    /// The key that was pressed and the whole combination. Used when the key is released.
    pressed: Option<(String, String)>,
    pub editor: Editor,
}

/// What is saved for pressed keys, for example `Ctrl+Shift+A`.
fn keys_of(input: &KeyInput) -> Option<String> {
    let key = Shortcut::name_of(&input.name)?;
    let held = [(input.win, "Meta+"), (input.ctrl, "Ctrl+"), (input.alt, "Alt+"), (input.shift, "Shift+")];
    let held: String = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    Some(held + &key)
}

impl Roblox {
    pub fn new(core: &Core) -> Self {
        Self {
            launcher_path: core.settings.text(LAUNCHER_PATH),
            recording: false,
            pressed: None,
            editor: Editor::new(core),
        }
    }

    pub fn show(&mut self, form: &mut Form) {
        self.launcher(form);
        self.windows(form);
        self.grid(form);

        form.section("PERFORMANCE");
        let on = form.core.settings.flag(limits::ENABLED, false);
        let hint = "Set the frames per second and the graphics of Roblox before every launch.\n\
            Open clients keep theirs until they are started again.";
        if let Some(on) = form.check_box("Limit FPS and Graphics", on, true, hint) {
            form.core.act(move |app| app.set_limits(on));
        }
        let (fps, graphics) = ("Frames per second, less uses less of the graphics card.", GRAPHICS_TIP);
        for (key, caption, hint, default, range, suffix) in [
            (limits::FPS, "FPS Limit", fps, limits::NORMAL.0, limits::FPS_RANGE, " FPS"),
            (limits::GRAPHICS, "Graphics", graphics, limits::NORMAL.1, limits::GRAPHICS_RANGE, ""),
            (limits::LOW_FPS, "FPS, Low Performance", fps, limits::LOWER.0, limits::FPS_RANGE, " FPS"),
            (limits::LOW_GRAPHICS, "Graphics, Low Performance", graphics, limits::LOWER.1, limits::GRAPHICS_RANGE, ""),
        ] {
            form.number(Number {
                key,
                caption,
                hint,
                default: default as f64,
                range: *range.start() as f64..=*range.end() as f64,
                suffix,
                indent: form::INDENT,
                enabled: on,
                ..Number::default()
            });
        }
        form.about("Right-click accounts and choose Low Performance for those that only wait.");

        let hint = "The memory of the graphics card (VRAM) of every open client and of all together.\n\
            It is measured while the Clients page is open, without asking Roblox.";
        form.setting(GRAPHICS_SHOWN, true, "VRAM on the Clients Page", hint);

        form.section("SERVERS");
        let about = "\"Join Lowest Ping\" is in the menu of the join button. It asks Roblox where its servers are and \
                     measures them from this computer, which takes a few seconds.";
        form.about(about);
        let hint = "Which servers \"Join Lowest Ping\" compares. \"Same Server\" always takes one with few players.";
        let row = form.row(18.0);
        form.caption(row, "Preferred Server", hint);
        let current = Prefer::load(&form.core.settings);
        for (prefer, caption, hint) in [
            (Prefer::Few, "Few Players", "The emptiest servers, the lowest ping wins."),
            (
                Prefer::Full,
                "Full",
                "The fullest servers with room for all accounts.\nWhen the ping is nearly the same, the fuller one wins.\n\
                 For several accounts there may be none.",
            ),
        ] {
            if form.option(caption, prefer == current, hint) {
                form.core.save_setting(Prefer::SETTING, prefer.key());
            }
        }
        for (key, caption, hint, default, range, suffix) in [
            (
                nearest::MOST,
                "Servers to Compare",
                "More servers find a lower ping, but need more time.\nRoblox is asked once for each of them.",
                nearest::MOST_DEFAULT,
                nearest::MOST_RANGE,
                "",
            ),
            (
                nearest::ENOUGH,
                "Good Enough Ping",
                "A server with this ping or a lower one is joined at once,\nwithout looking at the others.",
                nearest::ENOUGH_DEFAULT,
                nearest::ENOUGH_RANGE,
                " ms",
            ),
            (
                same_server::TRIES,
                "Tries for the Same Server",
                "How often accounts are sent until all of them are in one server.\nWho ends up somewhere else is sent again, \
                 and without room\nall of them go to another server.",
                same_server::TRIES_DEFAULT,
                same_server::TRIES_RANGE,
                "",
            ),
        ] {
            form.number(Number {
                key,
                caption,
                hint,
                default: default as f64,
                range: *range.start() as f64..=*range.end() as f64,
                suffix,
                ..Number::default()
            });
        }
        let hint = "How far the server of every open client is away.\nIt is measured while the Clients page is open.";
        form.setting(server_ping::SHOWN, true, "Ping on the Clients Page", hint);

        form.section("FIXES");
        let hint = "Moves RobloxPlayerInstaller.exe out of each Roblox version folder\n\
            on launch to stop the installer popup, then restores it on exit.";
        if let Some(on) = form.setting("roblox_installer_fix", false, "Roblox Installer Fix", hint) {
            form.core.act(move |app| app.set_installer_fix(on));
        }

        form.section("RAM OPTIMIZATION");
        let hint = "Periodically trim Roblox working-set memory to reduce RAM usage.\n\
            May causes crash when using this feature, use with caution.";
        if form.setting("optimize_roblox_ram", false, "Boost Roblox RAM Limit (May Cause Crash)", hint).is_some() {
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
            indent: form::INDENT,
            enabled: form.core.settings.flag("optimize_roblox_ram", false),
            ..Number::default()
        });

        self.editor.show(form);
    }

    fn launcher(&mut self, form: &mut Form) {
        form.section("LAUNCHER");
        form.about("Choose how Roblox is launched when you join a game.");
        let saved = form.core.settings.text(LAUNCHER);
        let current = LAUNCHERS.iter().position(|(key, ..)| *key == saved).unwrap_or(0);
        for (index, (key, caption, hint)) in LAUNCHERS.into_iter().enumerate() {
            if form.option(caption, index == current, hint) {
                form.core.save_setting(LAUNCHER, key);
            }
        }
        let custom = LAUNCHERS[current].0 == "custom";
        let row = form.inner_row(34.0);
        let (field, browse) = Form::split(row, 60.0);
        form.text_setting(field, LAUNCHER_PATH, &mut self.launcher_path, "Path to launcher .exe ...", custom);
        if form.button_at(browse, "Browse", |button| button.id("launcher").enabled(custom)).clicked() {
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
        if form.setting(RENAME, false, "Rename Roblox to", hint).is_some() {
            form.core.act(|app| app.update_renamer());
        }
        let on = form.core.settings.flag(RENAME, false);
        let row = form.inner_row(17.0);
        form.caption(row, "Mode:", "");
        let left = row.min.x + text_width(form.ui.ctx(), "Mode:", form::font()).ceil() + 6.0;
        let modes = [("Username", on, ""), ("Note", on, "")];
        let current = usize::from(form.core.settings.text(MODE) == "note");
        if let Some(mode) = radio_row(form.ui, row.with_min_x(left), &modes, current, 6.0) {
            form.core.save_setting(MODE, ["username", "note"][mode]);
        }
        let hint = "Show online status and local Roblox RAM and CPU usage.\n\
            Scans saved accounts every 5 seconds without using the Roblox API.";
        if let Some(on) = form.setting("presence_indicator", false, "Account Activity Monitor", hint) {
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
        form.caption(row, "Keybind", "Click the button, press a shortcut, then release its main key.");
        let place = area(row.max.x - 150.0, row.min.y, 150.0, row.height());

        let left = form.ui.input(|input| input.pointer.any_pressed() && !input.pointer.interact_pos().is_some_and(|at| place.contains(at)));
        if left {
            form.core.recorder.stop(RECORDING);
        }
        if self.recording && !form.core.recorder.is_on(RECORDING) {
            // Nothing was picked, the last keys work again.
            (self.recording, self.pressed) = (false, None);
            form.core.act(|app| app.update_grid_keys(0));
        }
        let keys = grid::keys(&form.core.settings);
        let caption = match (self.recording, &self.pressed) {
            (true, Some(_)) => "Release to assign",
            (true, None) => "Recording...",
            (false, _) => &keys,
        };
        let on = form.core.settings.flag(grid::ENABLED, false);
        let hint = format!("Click to record a global keybind. Press Escape to cancel.\nDefault: {}", grid::DEFAULT_KEYS);
        let clicked = form.button_at(place, caption, |button| button.id("grid keys").enabled(on).tip(&hint)).clicked();
        if clicked && !self.recording {
            self.recording = true;
            form.core.act(App::release_grid_keys);
            form.core.recorder.start(RECORDING, form.core.window(), |app, input| {
                let page = &mut app.pages.settings.roblox;
                if !input.pressed {
                    let Some((_, keys)) = page.pressed.take_if(|(key, _)| *key == input.name) else { return true };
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
        let press = |name: &str| KeyInput { name: name.into(), pressed: true, ..KeyInput::default() };
        let all = KeyInput { ctrl: true, shift: true, alt: true, win: true, ..press("a") };
        assert_eq!(keys_of(&all).as_deref(), Some("Meta+Ctrl+Alt+Shift+A"));
        assert_eq!(keys_of(&press("f5")).as_deref(), Some("F5"));
        assert_eq!(keys_of(&KeyInput { ctrl: true, ..press("ctrl") }), None);
        let keys = keys_of(&KeyInput { ctrl: true, ..press("pgup") }).unwrap();
        assert!(Shortcut::from_text(&keys).is_some());
    }

    #[test]
    fn full_servers_can_be_preferred() {
        let folder = tempfile::tempdir().unwrap();
        let _world = World::new(folder.path());
        let mut stage = stage(folder.path(), Section::Roblox);
        assert_eq!(Prefer::load(&stage.app.core.settings), Prefer::Few);
        stage.click(at(40.0, 767.0));
        assert_eq!(Prefer::load(&stage.app.core.settings), Prefer::Full);
        stage.click(at(40.0, 746.0));
        assert_eq!(Prefer::load(&stage.app.core.settings), Prefer::Few);
    }

    #[test]
    fn keys_for_the_grid_are_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        Settings::new(folder.path()).save(grid::ENABLED, true).unwrap();
        let mut stage = stage(folder.path(), Section::Roblox);
        stage.app.update_grid_keys(0);
        let keys = |text: &str| vec![Shortcut::from_text(text).unwrap()];
        assert_eq!(world.shortcuts(), keys("Ctrl+Shift+A"));

        let button = at(240.0, 382.0);
        stage.click(button);
        assert_eq!(world.shortcuts(), []);
        let ctrl = |name: &str, pressed| KeyInput { name: name.into(), pressed, ctrl: true, ..KeyInput::default() };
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

        // Another program has the keys for a moment at the start.
        stage.app.release_grid_keys();
        let other = grid::register("Ctrl+F2").unwrap();
        stage.app.update_grid_keys(1000);
        stage.settle();
        assert!(stage.app.core.grid_keys.is_none());
        assert!(stage.app.core.settings.flag(grid::ENABLED, false));
        assert_eq!(stage.dialog(), WindowKey::Main);
        drop(other);
        assert!(stage.wait(|app| app.core.grid_keys.is_some()));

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
