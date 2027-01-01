//! The program behind the windows: what the pages share, background work and timers.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use egui::Ui;
use serde_json::Value;

use super::appearance::Appearance;
use super::dialogs::{Dialog, Dialogs, Message};
use super::host::Shell;
use super::main_window::MainWindow;
use super::mouse_note;
use super::pages::{Page, Pages};
use super::raster::Backdrop;
use super::recorder::{KeyInput, Recorder};
use super::style::style;
use super::widgets::{Menu, MenuResult, OpenMenu};
use super::window::{WindowKey, WindowNews, WindowRequest, WindowSpec};
use crate::accounts::store::AccountStore;
use crate::core::language::{self, Language, shown};
use crate::core::{Failure, Settings, paths};
use crate::features::activity::ActivityMonitor;
use crate::features::anti_afk::AntiAfk;
use crate::features::auto_backup::AutoBackup;
use crate::features::auto_rejoin::AutoRejoin;
use crate::features::avatars::Avatars;
use crate::features::bitwarden::Bitwarden;
use crate::features::browser::Browsers;
use crate::features::clients::Owners;
use crate::features::client_list::ClientList;
use crate::features::cookies::CookieChecker;
use crate::features::diagnostics;
use crate::features::games::{Favorites, RecentGames};
use crate::features::recent_users::RecentUsers;
use crate::features::groups::Groups;
use crate::features::headless::HeadlessManager;
use crate::features::launching::LaunchService;
use crate::features::limits::Limits;
use crate::features::multi_roblox::MultiRoblox;
use crate::features::notices::Notices;
use crate::features::presets::Presets;
use crate::features::same_server::SameServer;
use crate::features::schedule::Schedule;
use crate::features::ram_boost::RamBoost;
use crate::features::renamer::Renamer;
use crate::features::roblox_plus::PlusChecker;
use crate::features::roblox_settings::RobloxSettings;
use crate::features::shortcuts::Shortcuts;
use crate::net;
use crate::platform::keys::GlobalShortcut;
use crate::platform::tray::Tray;
use crate::say;
use crate::theme::Role;

/// Work for the interface thread, sent by other threads.
pub type Job = Box<dyn FnOnce(&mut App) + Send>;
/// Something a control asked for. It runs when the frame is finished.
pub type Action = Box<dyn FnOnce(&mut App)>;

/// Hands work to other threads and results back to the interface.
#[derive(Clone)]
pub struct Tasks {
    sender: Sender<Job>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Tasks {
    /// Runs `job` on the interface thread.
    pub fn post(&self, job: impl FnOnce(&mut App) + Send + 'static) {
        if self.sender.send(Box::new(job)).is_ok() {
            (self.wake)();
        }
    }

    /// Draws the windows again because something they show has changed.
    pub fn refresh(&self) {
        self.post(|_| {});
    }

    /// Runs `work` on a new thread, then `done` with its result on the interface thread. After a panic nobody gets a
    /// result, then [`App::task_failed`] frees what waits for it.
    pub fn run<T: Send + 'static>(
        &self,
        name: &str,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        let (tasks, task) = (self.clone(), name.to_owned());
        let work = move || match catch_unwind(AssertUnwindSafe(work)) {
            Ok(result) => tasks.post(move |app| done(app, result)),
            Err(_) => tasks.post(move |app| app.task_failed(&task)),
        };
        if let Err(error) = thread::Builder::new().name(name.to_owned()).spawn(work) {
            say!("[ERROR] A background task could not start: {error}");
        }
    }
}

struct Timer {
    /// Setting a timer with the same name again replaces it.
    name: Option<&'static str>,
    at: Instant,
    action: Action,
}

/// Everything the pages and dialogs share.
pub struct Core {
    pub data_dir: PathBuf,
    pub store: Arc<AccountStore>,
    pub settings: Settings,
    pub appearance: Appearance,
    pub groups: Arc<Groups>,
    pub recent: Arc<RecentGames>,
    pub recent_users: Arc<RecentUsers>,
    pub favorites: Arc<Favorites>,
    pub presets: Arc<Presets>,
    pub schedule: Schedule,
    /// Since when presets run that the schedule has started, and their accounts.
    pub scheduled: HashMap<String, Vec<String>>,
    /// The encryption changes right now.
    pub encrypting: bool,
    pub launcher: Arc<LaunchService>,
    pub same_server: Arc<SameServer>,
    pub cookies: Arc<CookieChecker>,
    pub avatars: Arc<Avatars>,
    pub plus: Arc<PlusChecker>,
    pub browsers: Arc<Browsers>,
    pub bitwarden: Arc<Bitwarden>,
    pub client_list: Arc<ClientList>,
    pub notices: Notices,
    pub auto_backup: Arc<AutoBackup>,
    /// Why the last automatic backup did not work, empty otherwise.
    pub backup_problem: String,
    pub owners: Arc<Owners>,
    pub activity: Arc<ActivityMonitor>,
    pub auto_rejoin: Arc<AutoRejoin>,
    pub multi_roblox: Arc<MultiRoblox>,
    pub headless: Arc<HeadlessManager>,
    pub anti_afk: AntiAfk,
    pub shortcuts: Arc<Shortcuts>,
    pub renamer: Arc<Renamer>,
    pub ram_boost: Arc<RamBoost>,
    pub roblox_settings: Arc<RobloxSettings>,
    /// The keys that arrange the windows of Roblox, while they work.
    pub grid_keys: Option<GlobalShortcut>,
    /// The file of this program.
    pub program: PathBuf,
    pub recorder: Recorder,
    pub tasks: Tasks,
    pub dialogs: Dialogs,
    actions: Vec<Action>,
    timers: Vec<Timer>,
    menu: Option<(WindowKey, OpenMenu<Action>)>,
    /// The window that is drawn now or was drawn last.
    pub(super) window: WindowKey,
    requests: Vec<(WindowKey, WindowRequest)>,
    last_failure: Option<(String, Instant)>,
}

impl Core {
    /// Runs `action` with access to the whole program once the frame is finished.
    pub fn act(&mut self, action: impl FnOnce(&mut App) + 'static) {
        self.actions.push(Box::new(action));
    }

    pub fn after(&mut self, delay: Duration, action: impl FnOnce(&mut App) + 'static) {
        self.timers.push(Timer { name: None, at: Instant::now() + delay, action: Box::new(action) });
    }

    /// Like [`Self::after`], but starting it again replaces the last one.
    pub fn restart_timer(&mut self, name: &'static str, delay: Duration, action: impl FnOnce(&mut App) + 'static) {
        self.stop_timer(name);
        self.timers.push(Timer { name: Some(name), at: Instant::now() + delay, action: Box::new(action) });
    }

    pub fn stop_timer(&mut self, name: &str) {
        self.timers.retain(|timer| timer.name != Some(name));
    }

    pub fn window(&self) -> WindowKey {
        self.window
    }

    pub fn request(&mut self, window: WindowKey, request: WindowRequest) {
        self.requests.push((window, request));
    }

    /// Puts a text on the clipboard.
    pub fn copy(&mut self, text: String) {
        self.request(self.window, WindowRequest::Copy(text));
    }

    /// Like [`Self::copy`] for passwords and cookies.
    pub fn copy_secret(&mut self, text: String) {
        self.request(self.window, WindowRequest::CopySecret(text));
    }

    /// Opens a web page in the browser of the system.
    pub fn open_link(&mut self, link: &str) {
        if let Err(error) = crate::platform::open_link(link) {
            say!("[ERROR] Could not open {link}: {error}");
        }
    }

    /// Opens a menu in the window that is drawn now.
    pub fn open_menu(&mut self, at: egui::Pos2, menu: Menu<Action>) {
        if !menu.is_empty() {
            self.menu = Some((self.window, OpenMenu::new(menu, at)));
        }
    }

    /// Opens a menu below or above a control.
    pub fn open_menu_for(&mut self, control: egui::Rect, menu: Menu<Action>) {
        if !menu.is_empty() {
            self.menu = Some((self.window, OpenMenu::for_control(menu, control)));
        }
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn open(&mut self, dialog: impl Dialog) {
        self.dialogs.open(self.window, Box::new(dialog));
    }

    pub fn show_error(&mut self, title: &str, text: impl Into<String>) {
        let text = text.into();
        if !text.is_empty() {
            self.open(Message::error(title, text));
        }
    }

    pub fn show_info(&mut self, title: &str, text: impl Into<String>) {
        self.open(Message::information(title, text));
    }

    /// Asks a question and runs `yes` when the user agrees.
    pub fn ask(
        &mut self,
        title: &str,
        text: impl Into<String>,
        yes_is_default: bool,
        yes: impl FnOnce(&mut App) + 'static,
    ) {
        self.open(Message::question(title, text, yes_is_default, yes));
    }

    /// Explains why something did not work. Repeating the same message at once is useless.
    pub fn show_failure(&mut self, failure: &Failure) {
        let key = format!("{}|{}|{}", failure.code, failure.title, failure.message);
        let now = Instant::now();
        if self.last_failure.as_ref().is_some_and(|(last, at)| *last == key && now - *at < Duration::from_secs(3)) {
            return;
        }
        self.last_failure = Some((key, now));
        self.open(Message::failure(failure));
    }

    /// Saves a setting. Problems are only logged, the setting is still used until the end.
    pub fn save_setting(&self, key: &str, value: impl Into<Value>) {
        if let Err(error) = self.settings.save(key, value) {
            say!("[WARNING] The settings could not be saved: {error}");
        }
    }
}

pub struct App {
    pub core: Core,
    pub pages: Pages,
    pub main: MainWindow,
    receiver: Receiver<Job>,
    /// A result or a timer has come since the windows were drawn.
    has_news: bool,
    quit: bool,
    /// The icon next to the clock, while the windows can hide there.
    pub(super) tray: Option<Tray>,
    /// The icon that is only there while a notification is shown.
    pub(super) notice_icon: Option<Tray>,
    /// Whether the program has to be started again after its end.
    pub starts_again: bool,
    /// Whether the next start uses the folder from the settings again.
    pub forgets_data_dir: bool,
    /// What waits for a theme to be saved.
    pub(super) after_theme_save: Option<Action>,
}

impl App {
    pub fn new(data_dir: &Path, store: Arc<AccountStore>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = channel();
        let settings = Settings::new(data_dir);
        language::set(Language::load(&settings));
        let tasks = Tasks { sender, wake: Arc::new(wake) };
        let accounts = Arc::downgrade(&store);
        net::watch_cookies(move |old, new| {
            let Some(accounts) = accounts.upgrade() else { return false };
            if let Err(error) = accounts.renew_cookie(old, new) {
                say!("[WARNING] A cookie that Roblox has renewed could not be saved: {error}");
            }
            true
        });
        let console = tasks.clone();
        diagnostics::set_console_wakeup(move || console.refresh());
        let storage = paths::local_app_data().join("Roblox").join("LocalStorage");
        let multi_roblox = Arc::new(MultiRoblox::new(data_dir.to_owned(), paths::app_dir(), storage));
        let mut launcher = LaunchService::new(store.clone(), settings.clone());
        let gate = multi_roblox.clone();
        launcher.gate = Box::new(move || gate.wait_for_turn());
        let roblox_settings = Arc::new(RobloxSettings::new(data_dir, settings.clone()));
        let prepare = roblox_settings.clone();
        launcher.prepare = Box::new(move || prepare.apply_saved().map(drop));
        launcher.limits = Some(Arc::new(Limits::new(settings.clone(), roblox_settings.clone())));
        let launcher = Arc::new(launcher);
        let owners = Arc::new(Owners::new(store.clone()));
        let (status, windows, note) = (tasks.clone(), tasks.clone(), tasks.clone());
        let progress = tasks.clone();
        let same_server =
            SameServer::new(store.clone(), settings.clone(), launcher.clone(), owners.clone(), move || {
                progress.refresh();
            });
        let headless = HeadlessManager::new(store.clone(), owners.clone(), settings.clone(), move || {
            windows.refresh();
        });
        let headless = Arc::new(headless);
        let anti_afk = AntiAfk::new(store.clone(), owners.clone(), headless.clone(), move |text| {
            note.post(move |app| app.pages.anti_afk.countdown = text);
        });
        let mut auto_rejoin = AutoRejoin::open(
            data_dir,
            store.clone(),
            settings.clone(),
            launcher.clone(),
            owners.clone(),
            move || status.refresh(),
        );
        let alarm = tasks.clone();
        auto_rejoin.alarm = Box::new(move |notice| alarm.post(move |app| app.notice(notice)));
        let auto_rejoin = Arc::new(auto_rejoin);
        let mut cookies = CookieChecker::new(store.clone(), settings.clone());
        let alarm = tasks.clone();
        cookies.alarm = Box::new(move |notice| alarm.post(move |app| app.notice(notice)));
        let core = Core {
            multi_roblox,
            headless,
            anti_afk,
            shortcuts: Arc::new(Shortcuts::new(data_dir)),
            renamer: Arc::new(Renamer::new(store.clone(), owners.clone(), settings.clone())),
            ram_boost: Arc::new(RamBoost::new(settings.clone())),
            roblox_settings,
            grid_keys: None,
            program: std::env::current_exe().unwrap_or_default(),
            recorder: Recorder::default(),
            activity: Arc::new(ActivityMonitor::new(store.clone(), owners.clone())),
            auto_rejoin,
            notices: Notices::default(),
            auto_backup: Arc::new(AutoBackup::open(data_dir, store.clone())),
            backup_problem: String::new(),
            client_list: Arc::new(ClientList::new(
                store.clone(),
                owners.clone(),
                settings.clone(),
                launcher.pings.clone(),
            )),
            owners,
            launcher,
            same_server: Arc::new(same_server),
            cookies: Arc::new(cookies),
            avatars: Arc::new(Avatars::new(data_dir, store.clone(), settings.clone())),
            plus: Arc::new(PlusChecker::new(store.clone(), settings.clone())),
            bitwarden: Arc::new(Bitwarden::new(settings.clone())),
            browsers: Arc::new(Browsers::new(data_dir, store.clone(), settings.clone())),
            data_dir: data_dir.to_owned(),
            store,
            groups: Arc::new(Groups::open(data_dir)),
            recent: Arc::new(RecentGames::open(data_dir)),
            recent_users: Arc::new(RecentUsers::open(data_dir)),
            favorites: Arc::new(Favorites::open(data_dir)),
            presets: Arc::new(Presets::open(data_dir)),
            schedule: Schedule::open(data_dir),
            scheduled: HashMap::new(),
            encrypting: false,
            appearance: Appearance::new(data_dir, settings.clone(), &tasks),
            settings,
            tasks,
            dialogs: Dialogs::default(),
            actions: Vec::new(),
            timers: Vec::new(),
            menu: None,
            window: WindowKey::Main,
            requests: Vec::new(),
            last_failure: None,
        };
        let main = MainWindow::new(&core);
        let pages = Pages::new(&core);
        Self {
            core,
            pages,
            main,
            receiver,
            has_news: false,
            quit: false,
            tray: None,
            notice_icon: None,
            starts_again: false,
            forgets_data_dir: false,
            after_theme_save: None,
        }
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }

    /// Ends the program and starts it again.
    pub fn restart(&mut self) {
        self.starts_again = true;
        self.quit();
    }

    /// Runs what the controls of the last frame asked for.
    pub fn run_actions(&mut self) {
        // An action can add more actions.
        while !self.core.actions.is_empty() {
            for action in std::mem::take(&mut self.core.actions) {
                action(self);
            }
        }
    }

    /// Runs the results of background work. Returns whether there were any.
    pub fn run_jobs(&mut self) -> bool {
        let mut any = false;
        while let Ok(job) = self.receiver.try_recv() {
            job(self);
            any = true;
        }
        self.has_news |= any;
        self.run_actions();
        any
    }

    fn run_timers(&mut self, now: Instant) -> Option<Instant> {
        loop {
            let due = self.core.timers.iter().position(|timer| timer.at <= now);
            let Some(index) = due else { break };
            let timer = self.core.timers.swap_remove(index);
            (timer.action)(self);
            self.has_news = true;
        }
        self.run_actions();
        self.next_timer()
    }

    fn next_timer(&self) -> Option<Instant> {
        self.core.timers.iter().map(|timer| timer.at).min()
    }

    pub(super) fn background_failed(&mut self, path: &str, text: String) {
        if let Some(failure) = self.core.appearance.failed(path, text) {
            self.core.show_failure(&failure);
        }
    }

    pub fn show_page(&mut self, page: Page, ui: &mut Ui, rect: egui::Rect) {
        self.pages.show(page, &mut self.core, ui, rect);
    }

    fn show_menu(&mut self, key: WindowKey, ui: &Ui) {
        let Some((window, menu)) = self.core.menu.take_if(|(window, _)| *window == key) else {
            return;
        };
        match menu.show(ui) {
            MenuResult::Open(menu) => self.core.menu = Some((window, menu)),
            MenuResult::Picked(action) => self.core.actions.push(action),
            MenuResult::Closed => {}
        }
    }
}

impl Shell for App {
    fn windows(&mut self, ctx: &egui::Context) -> Vec<WindowSpec> {
        let mut windows = self.main.windows(&self.core);
        windows.extend(self.core.dialogs.windows(ctx));
        windows.extend(self.pages.anti_afk.note().map(|(text, size)| mouse_note::window(ctx, text, size)));
        let background = &mut self.core.appearance.background;
        background.keep(|key| windows.iter().any(|window| window.key == key));
        let is_seen = |window: &WindowSpec| match window.key {
            WindowKey::Main => window.visible && !self.main.minimized,
            WindowKey::Page(_) => window.visible,
            _ => false,
        };
        background.pause(!windows.iter().any(is_seen));
        // Everything inside of the windows is translated where it is painted.
        for window in &mut windows {
            window.title = shown(&window.title).into_owned();
        }
        windows
    }

    fn show(&mut self, key: WindowKey, ui: &mut Ui) {
        self.core.window = key;
        if let Some((window, menu)) = &mut self.core.menu
            && *window == key
        {
            menu.take_keys(ui);
        }
        match key {
            WindowKey::Main => self.show_main(ui),
            WindowKey::Page(page) => self.show_detached(page, ui),
            WindowKey::Dialog(id) => Dialogs::show(&mut self.core, id, ui),
            WindowKey::MouseNote => {
                if let Some((text, size)) = self.pages.anti_afk.note() {
                    mouse_note::show(ui, text, size);
                }
            }
        }
        self.show_menu(key, ui);
        self.run_actions();
    }

    fn backdrop(&mut self, key: WindowKey, size: [usize; 2]) -> Backdrop<'_> {
        let s = style();
        let has_picture = s.media && key != WindowKey::MouseNote;
        let background = &mut self.core.appearance.background;
        let picture = if has_picture { background.picture(key, size, s.palette[Role::Bg]) } else { None };
        picture.map_or(Backdrop::Color(s.solid_bg), Backdrop::Picture)
    }

    fn key(&mut self, window: WindowKey, input: &KeyInput) -> bool {
        self.record(window, input)
    }

    fn news(&mut self, key: WindowKey, news: WindowNews) {
        if news == WindowNews::Focused(false) {
            self.core.recorder.window_left(key);
        }
        match (key, news) {
            (WindowKey::Dialog(id), WindowNews::CloseRequested) => Dialogs::dismiss(&mut self.core, id),
            (WindowKey::Dialog(id), WindowNews::Resized(size)) => self.core.dialogs.resized(id, size),
            _ => self.main_window_news(key, news),
        }
        self.run_actions();
    }

    fn tick(&mut self, now: Instant) -> Option<Instant> {
        diagnostics::pulse();
        self.run_jobs();
        self.pages.console.update();
        self.run_timers(now)
    }

    fn next_tick(&self) -> Option<Instant> {
        self.next_timer()
    }

    fn has_news(&mut self) -> bool {
        std::mem::take(&mut self.has_news)
    }

    fn requests(&mut self) -> Vec<(WindowKey, WindowRequest)> {
        std::mem::take(&mut self.core.requests)
    }

    fn finished(&self) -> bool {
        self.quit
    }
}

#[cfg(test)]
mod tests {
    use crate::net::{Request, testing};
    use crate::ui::headless;

    #[test]
    fn a_new_timer_is_known_at_once_and_only_news_are_drawn() {
        use crate::ui::host::Shell;
        use std::time::{Duration, Instant};
        let folder = tempfile::tempdir().unwrap();
        let mut stage = headless::testing::stage(folder.path());
        let app = &mut stage.app;
        let now = Instant::now();
        app.tick(now);
        app.has_news();
        app.core.restart_timer("test", Duration::from_millis(350), |_| {});
        assert!(app.next_tick().is_some_and(|at| at <= Instant::now() + Duration::from_millis(350)));
        app.tick(now);
        assert!(!app.has_news(), "nothing has happened yet");
        app.tick(now + Duration::from_secs(1));
        assert!(app.has_news() && !app.has_news());
    }

    #[test]
    fn a_panic_in_the_background_frees_what_waits() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = headless::testing::stage(folder.path());
        stage.app.core.encrypting = true;
        let work = || -> bool { panic!("a test") };
        stage.app.core.tasks.run("encryption", work, |_, _| unreachable!());
        assert!(stage.wait(|app| !app.core.encrypting));
        assert_eq!(stage.titles(), ["Something Went Wrong"]);
    }

    #[test]
    fn a_cookie_that_roblox_renews_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let stage = headless::testing::stage(folder.path());
        let record = serde_json::json!({"cookie": "an old cookie", "user_id": 44, "note": "main"});
        stage.app.core.store.insert("D", record.as_object().unwrap().clone(), true).unwrap();
        testing::set(|_| testing::reply_with(403, "set-cookie", ".ROBLOSECURITY=_|WARNING:-|_renewed; path=/"));
        let page = "https://friends.roblox.com/v1/users/1/request-friendship";
        Request::post(page).cookie("an old cookie").send().unwrap();
        // The next start of the program finds it too.
        let store = crate::accounts::store::AccountStore::open(folder.path(), None).unwrap();
        for store in [&*stage.app.core.store, &store] {
            let account = store.get("D").unwrap();
            assert_eq!((account.cookie.as_str(), account.note.as_str()), ("_|WARNING:-|_renewed", "main"));
            assert_eq!(store.get("A").unwrap().cookie, "A");
        }
    }
}
