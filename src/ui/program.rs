//! The program from the password window to the end.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use super::app::{App, Tasks};
use super::dialogs::Message;
use super::host::{Shell, Waker};
use super::raster::Backdrop;
use super::recorder::KeyInput;
use super::splash::{self, Splash};
use super::style::style;
use super::unlock::{Unlock, Unlocked};
use super::window::{WindowKey, WindowNews, WindowRequest, WindowSpec};
use crate::accounts::AccountStore;
use crate::accounts::store::StartupError;
use crate::features::{diagnostics, updater};
use crate::say;

pub enum End {
    Quit,
    /// Start again. Tells whether to use the folder from the settings.
    Restart(bool),
    Failed(StartupError),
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
}

impl Program {
    pub fn new(
        data_dir: &Path,
        waker: Waker,
        tasks: Arc<OnceLock<Tasks>>,
        store: Option<AccountStore>,
        smoke_test: bool,
    ) -> Self {
        let mut program =
            Self { data_dir: data_dir.to_owned(), waker, tasks, smoke_test, locked: None, app: None, end: None };
        match store {
            Some(store) => program.open(store),
            None => {
                let waker = program.waker.clone();
                program.locked = Some(Unlock::new(program.data_dir.clone(), move || waker.wake()));
            }
        }
        program
    }

    fn open(&mut self, store: AccountStore) {
        diagnostics::set_startup_stage("creating main window");
        let recovered = store.recovered_from().map(|path| path.display().to_string());
        let waker = self.waker.clone();
        let mut app = App::new(&self.data_dir, Arc::new(store), move || waker.wake());
        let _ = self.tasks.set(app.core.tasks.clone());
        if self.smoke_test {
            app.core.after(Duration::from_millis(500), App::quit);
            self.app = Some(app);
            return;
        }
        if app.core.settings.flag("startup_splash", true) {
            app.splash = Some(Splash::default());
            app.core.after(Duration::from_secs_f32(splash::TIME), |app| app.splash = None);
        }
        app.start_services();
        updater::clean_up(app.core.program.clone());
        app.core.after(Duration::from_millis(500), App::check_for_updates_at_start);
        app.core.after(Duration::from_millis(2500), App::check_cookies_at_start);
        if let Some(path) = recovered {
            let text = format!(
                "The latest saved accounts could not be opened. Your previous saved copy was loaded instead. \
                 Recent changes may be missing.\n\nBackup:\n{path}"
            );
            app.core.open(Message::warning("Accounts Recovered", text));
        }
        let tasks = app.core.tasks.clone();
        diagnostics::pulse();
        diagnostics::watch_interface(move || tasks.post(|_| diagnostics::pulse()));
        say!("[INFO] UI ready");
        self.app = Some(app);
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
        self.app.as_mut()?.tick(now)
    }

    fn key(&mut self, window: WindowKey, input: &KeyInput) -> bool {
        self.app.as_mut().is_some_and(|app| app.key(window, input))
    }

    fn requests(&mut self) -> Vec<(WindowKey, WindowRequest)> {
        self.app.as_mut().map(App::requests).unwrap_or_default()
    }

    fn finished(&self) -> bool {
        self.end.is_some() || self.app.as_ref().is_some_and(App::finished)
    }
}
