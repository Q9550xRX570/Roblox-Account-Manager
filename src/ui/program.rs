//! The program from the password window to the end.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use super::app::{App, Tasks};
use super::dialogs::Message;
use super::host::{Shell, Waker};
use super::raster::Backdrop;
use super::recorder::KeyInput;
use super::style::{Interface, style};
use super::unlock::{self, Unlock, Unlocked};
use super::window::{WindowKey, WindowNews, WindowRequest, WindowSpec};
use crate::accounts::AccountStore;
use crate::accounts::store::StartupError;
use crate::core::{Settings, build};
use crate::features::multi_roblox::{self, Method};
use crate::features::{browser, diagnostics, start_request, updater};
use crate::platform::{self, Instance};
use crate::say;

pub enum End {
    Quit,
    /// Start again. Tells whether to use the folder from the settings.
    Restart(bool),
    Failed(StartupError),
}

/// What the log begins with, so it tells which program it comes from and what is turned on.
/// Contains no names, because the user can share the log.
pub fn describe(settings: &Settings) -> [String; 2] {
    let is_chosen = settings.get(Interface::SETTING).is_some();
    let interface = if is_chosen { Interface::load(settings).name() } else { "not chosen" };
    let launcher = Some(settings.text("roblox_launcher")).filter(|launcher| !launcher.is_empty());
    let method = settings.flag(multi_roblox::ENABLED, false).then(|| Method::load(settings).name());
    [
        format!("Build: {}, {}, {}", build(), platform::system_name(), platform::machine::architecture()),
        format!(
            "Interface: {interface}, launcher: {}, Multi Roblox: {}",
            launcher.as_deref().unwrap_or("default"),
            method.unwrap_or("off"),
        ),
    ]
}

pub struct Program {
    data_dir: PathBuf,
    waker: Waker,
    /// Gives the message hook, which exists earlier, a way to reach the program.
    tasks: Arc<OnceLock<Tasks>>,
    smoke_test: bool,
    locked: Option<Unlock>,
    app: Option<App>,
    end: Option<End>,
    /// The user started another copy, which wants this one to be seen.
    called: Arc<AtomicBool>,
    /// The preset to start.
    request: Option<String>,
}

impl Program {
    pub fn new(
        data_dir: &Path,
        waker: Waker,
        tasks: Arc<OnceLock<Tasks>>,
        store: Option<AccountStore>,
        smoke_test: bool,
    ) -> Self {
        let mut program = Self {
            data_dir: data_dir.to_owned(),
            waker,
            tasks,
            smoke_test,
            locked: None,
            app: None,
            end: None,
            called: Arc::default(),
            request: None,
        };
        match store {
            Some(store) => program.open(store),
            None => {
                let waker = program.waker.clone();
                program.locked = Some(Unlock::new(program.data_dir.clone(), move || waker.wake()));
                program.start_request();
            }
        }
        program
    }

    /// Comes to the front whenever the user starts another copy.
    pub fn listen(&mut self, instance: Instance) {
        let (called, waker) = (self.called.clone(), self.waker.clone());
        let listening = instance.listen(move || {
            called.store(true, Ordering::Release);
            waker.wake();
        });
        if let Err(error) = listening {
            say!("[WARNING] Another copy of the program will not be noticed: {error}");
        }
    }

    fn open(&mut self, store: AccountStore) {
        diagnostics::set_startup_stage("creating main window");
        let recovered = store.recovered_from().map(|path| path.display().to_string());
        let waker = self.waker.clone();
        let mut app = App::new(&self.data_dir, Arc::new(store), move || waker.wake());
        let _ = self.tasks.set(app.core.tasks.clone());
        if self.smoke_test {
            app.core.after(Duration::from_millis(500), App::quit);
        } else {
            start(&mut app, self.waker.clone());
        }
        if let Some(path) = recovered {
            let text = format!(
                "The latest saved accounts could not be opened. Your previous saved copy was loaded instead. \
                 Recent changes may be missing.\n\nBackup:\n{path}"
            );
            app.core.open(Message::warning("Accounts Recovered", text));
        }
        self.app = Some(app);
        self.start_request();
    }

    /// Starts the preset of the shortcut this or another copy was opened with.
    fn start_request(&mut self) {
        // It waits here while the password is missing.
        self.request = start_request::take(&self.data_dir).or(self.request.take());
        if let Some(app) = &mut self.app
            && let Some(preset) = self.request.take()
        {
            say!("[INFO] Starting the preset {preset} of a shortcut.");
            app.launch_preset(&preset);
        }
    }

    fn check_unlocked(&mut self) {
        let Some(result) = self.locked.as_mut().and_then(|locked| locked.result.take()) else { return };
        self.locked = None;
        match result {
            Unlocked::Open(store) => self.open(*store),
            Unlocked::Failed(error) => self.end = Some(End::Failed(error)),
            Unlocked::Cancelled => self.end = Some(End::Quit),
            Unlocked::Restart(forgets) => self.end = Some(End::Restart(forgets)),
        }
    }

    /// Cleans up and tells what comes next.
    pub fn finish(mut self) -> End {
        if let Some(mut app) = self.app.take() {
            app.stop_services();
            if app.starts_again {
                return End::Restart(app.forgets_data_dir);
            }
        }
        self.end.unwrap_or(End::Quit)
    }
}

/// Everything that works next to the windows. The smoke test and the tests leave it out.
fn start(app: &mut App, waker: Waker) {
    app.start_services();
    updater::restore(&app.core.program);
    updater::clean_up(app.core.program.clone());
    browser::clean_up();
    app.core.after(Duration::from_millis(500), App::check_for_updates_at_start);
    app.core.after(Duration::from_millis(2500), App::check_cookies_at_start);
    diagnostics::pulse();
    // The interface answers whenever it is woken. Without a result nothing is drawn.
    diagnostics::watch_interface(move || waker.wake());
    say!("[INFO] UI ready");
}

impl Shell for Program {
    fn windows(&mut self, ctx: &egui::Context) -> Vec<WindowSpec> {
        self.check_unlocked();
        match (&mut self.app, &self.locked) {
            (Some(app), _) => app.windows(ctx),
            (_, Some(locked)) => locked.windows(ctx),
            _ => Vec::new(),
        }
    }

    fn show(&mut self, key: WindowKey, ui: &mut egui::Ui) {
        if let Some(app) = &mut self.app {
            app.show(key, ui);
        } else if let Some(locked) = &mut self.locked {
            locked.show(key, ui);
        }
    }

    fn backdrop(&mut self, key: WindowKey, size: [usize; 2]) -> Backdrop<'_> {
        match &mut self.app {
            Some(app) => app.backdrop(key, size),
            None => Backdrop::Color(style().solid_bg),
        }
    }

    fn news(&mut self, key: WindowKey, news: WindowNews) {
        if let Some(app) = &mut self.app {
            app.news(key, news);
        } else if let (Some(locked), WindowNews::CloseRequested) = (&mut self.locked, news) {
            locked.close(key);
        }
    }

    fn tick(&mut self, now: Instant) -> Option<Instant> {
        if let Some(locked) = &mut self.locked {
            locked.tick();
        }
        self.app.as_ref()?;
        if self.called.swap(false, Ordering::AcqRel) {
            self.app.as_mut()?.come_back();
            self.start_request();
        }
        let app = self.app.as_mut()?;
        app.tick(now)
    }

    fn next_tick(&self) -> Option<Instant> {
        self.app.as_ref().and_then(App::next_tick)
    }

    fn has_news(&mut self) -> bool {
        // The password window does not say what its work has changed.
        self.app.as_mut().is_none_or(App::has_news)
    }

    fn key(&mut self, window: WindowKey, input: &KeyInput) -> bool {
        self.app.as_mut().is_some_and(|app| app.key(window, input))
    }

    fn requests(&mut self) -> Vec<(WindowKey, WindowRequest)> {
        match &mut self.app {
            Some(app) => app.requests(),
            None if self.called.swap(false, Ordering::AcqRel) => {
                self.start_request();
                vec![(unlock::PASSWORD, WindowRequest::Focus)]
            }
            None => Vec::new(),
        }
    }

    fn finished(&self) -> bool {
        self.end.is_some() || self.app.as_ref().is_some_and(App::finished)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    /// The program without its work in the background.
    fn program(folder: &Path, store: Option<AccountStore>) -> Program {
        Program::new(folder, Waker::new(|| {}), Arc::default(), store, true)
    }

    fn windows(program: &mut Program) -> Vec<WindowSpec> {
        let (ctx, _) = crate::ui::new_context();
        // Like the host, which does it before it opens the first windows.
        program.tick(Instant::now());
        program.windows(&ctx)
    }

    #[test]
    fn the_first_window_is_the_main_window() {
        for interface in [None, Some("Classic"), Some("Modern")] {
            let folder = tempfile::tempdir().unwrap();
            // Older versions had a loading screen, its setting can still be in the file.
            let settings = json!({"startup_splash": true, "hide_to_system_tray": true, "interface": interface});
            fs::write(folder.path().join("ui_settings.json"), settings.to_string()).unwrap();
            let store = AccountStore::open(folder.path(), None).unwrap();
            let windows = windows(&mut program(folder.path(), Some(store)));
            let [main] = &windows[..] else { panic!("{interface:?}: {windows:?}") };
            assert_eq!(main.key, WindowKey::Main);
            assert!(main.visible && main.taskbar && !main.passive);
            assert_eq!(main.rounded, interface == Some("Modern"));
        }
    }

    #[test]
    fn the_main_window_follows_the_password_window() {
        let folder = tempfile::tempdir().unwrap();
        let mut program = program(folder.path(), None);
        let keys = |program: &mut Program| windows(program).iter().map(|window| window.key).collect::<Vec<_>>();
        assert_eq!(keys(&mut program), [unlock::PASSWORD]);
        let store = AccountStore::open(folder.path(), None).unwrap();
        program.locked.as_mut().unwrap().result = Some(Unlocked::Open(Box::new(store)));
        assert_eq!(keys(&mut program), [WindowKey::Main]);
    }

    #[test]
    fn a_shortcut_starts_a_preset_after_the_password() {
        let folder = tempfile::tempdir().unwrap();
        start_request::write(folder.path(), "Gone").unwrap();
        let mut program = program(folder.path(), None);
        assert_eq!(windows(&mut program).len(), 1);
        let store = AccountStore::open(folder.path(), None).unwrap();
        program.locked.as_mut().unwrap().result = Some(Unlocked::Open(Box::new(store)));
        let titles = |program: &mut Program| windows(program).into_iter().map(|window| window.title).collect::<Vec<_>>();
        assert_eq!(titles(&mut program).last().unwrap(), "Preset Not Found");
        // The next one comes from another copy.
        start_request::write(folder.path(), "Also gone").unwrap();
        program.called.store(true, Ordering::Release);
        assert_eq!(titles(&mut program).len(), 3);
        assert_eq!(titles(&mut program).len(), 3, "each request counts once");
    }

    #[test]
    fn recovered_accounts_are_told_above_the_main_window() {
        let folder = tempfile::tempdir().unwrap();
        let backup = json!({"accounts": {}, "secure_settings": {}});
        fs::write(folder.path().join("saved_accounts.json"), "{\"accounts\": {").unwrap();
        fs::write(folder.path().join("saved_accounts.json.bak"), backup.to_string()).unwrap();
        let store = AccountStore::open(folder.path(), None).unwrap();
        let windows = windows(&mut program(folder.path(), Some(store)));
        let [main, message] = &windows[..] else { panic!("{windows:?}") };
        assert_eq!((main.key, message.title.as_str()), (WindowKey::Main, "Accounts Recovered"));
        assert_eq!(message.owner, Some(WindowKey::Main));
        assert!(message.modal);
    }

    #[test]
    fn leaving_the_password_window_ends_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let mut program = program(folder.path(), None);
        program.locked = Some(Unlock::new(folder.path().to_owned(), || {}));
        assert!(!windows(&mut program).is_empty() && !program.finished());
        program.news(unlock::PASSWORD, WindowNews::CloseRequested);
        // The host asks again right after the windows, which are gone.
        assert!(windows(&mut program).is_empty() && program.finished());
    }

    #[test]
    fn the_log_begins_with_the_build_and_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        let [program, chosen] = describe(&settings);
        assert!(program.starts_with(&format!("Build: {}, {}", build(), platform::system_name())), "{program}");
        assert_eq!(chosen, "Interface: not chosen, launcher: default, Multi Roblox: off");
        settings.save(Interface::SETTING, "Modern").unwrap();
        settings.save("roblox_launcher", "bloxstrap").unwrap();
        settings.save(multi_roblox::ENABLED, true).unwrap();
        settings.save("multi_roblox_method", "handle64").unwrap();
        assert_eq!(describe(&settings)[1], "Interface: Modern, launcher: bloxstrap, Multi Roblox: Handle64");
    }
}
