//! Draws the windows of the program without a screen and saves them as pictures.
//!
//! ```text
//! cargo run --release --example screens -- <output folder> [data folder] [scale]
//! ```
//!
//! Without a data folder a profile with made-up accounts is used.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use ram::accounts::store::AccountStore;
use ram::core::Failure;
use ram::features::auto_rejoin::Config;
use ram::features::updater::Release;
use ram::ui::app::App;
use ram::ui::dialogs::{
    AccountCreator, Choice, GamesSelector, ImportCookies, ImportPasswords, Input, Javascript, Message, Note,
    PrivateServers, Update,
};
use ram::ui::headless::Headless;
use ram::ui::host::Shell;
use ram::ui::pages::Page;
use ram::ui::pages::settings::Section;
use ram::ui::raster::Backdrop;
use ram::ui::recorder::KeyInput;
use ram::ui::window::{WindowKey, WindowNews};

struct Stage {
    app: App,
    /// Only for measuring text.
    ctx: egui::Context,
    windows: HashMap<WindowKey, Headless>,
    scale: f32,
    folder: PathBuf,
}

impl Stage {
    fn new(data_dir: &Path, folder: &Path, scale: f32) -> Self {
        let store = AccountStore::open(data_dir, None).expect("the data folder can be opened");
        let app = App::new(data_dir, store, || {});
        let (ctx, _) = ram::ui::new_context();
        Self { app, ctx, windows: HashMap::new(), scale, folder: folder.to_owned() }
    }

    /// Draws every window once. The events go to one of them.
    fn frame(&mut self, target: Option<WindowKey>, events: &[Event]) {
        self.app.tick(Instant::now());
        let specs = self.app.windows(&self.ctx);
        self.windows.retain(|key, _| specs.iter().any(|spec| spec.key == *key));
        for spec in specs {
            let window = self.windows.entry(spec.key).or_insert_with(|| Headless::new(spec.size, self.scale));
            window.resize(spec.size);
            let [width, height] = window.resolution();
            let color = match self.app.backdrop(spec.key, [width, height]) {
                Backdrop::Color(color) => color,
                _ => egui::Color32::BLACK,
            };
            let events = if target == Some(spec.key) { events.to_vec() } else { Vec::new() };
            window.frame(events, color, |ui| self.app.show(spec.key, ui));
        }
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(None, &[]);
            for window in self.windows.values_mut() {
                window.skip_time(1.0);
            }
        }
        self.frame(None, &[]);
    }

    fn press(&mut self, window: WindowKey, at: Pos2, button: PointerButton) {
        self.frame(Some(window), &[Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let event = Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
            self.frame(Some(window), &[event]);
        }
        self.settle();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.press(WindowKey::Main, pos2(x, y), PointerButton::Primary);
    }

    /// The newest dialog.
    fn dialog(&self) -> WindowKey {
        let dialogs = self.windows.keys().filter_map(|key| match key {
            WindowKey::Dialog(id) => Some(*id),
            _ => None,
        });
        dialogs.max().map_or(WindowKey::Main, WindowKey::Dialog)
    }

    fn page_picture(&mut self, name: &str, page: Page) {
        self.app.open_page(page);
        self.settle();
        self.save(WindowKey::Main, name);
    }

    fn dialog_picture(&mut self, name: &str, open: impl FnOnce(&mut App) + 'static) {
        self.app.core.act(open);
        self.app.run_actions();
        self.settle();
        let dialog = self.dialog();
        self.save(dialog, name);
        self.app.news(dialog, WindowNews::CloseRequested);
        self.settle();
    }

    fn save(&self, window: WindowKey, name: &str) {
        let path = self.folder.join(format!("{name}.png"));
        match self.windows.get(&window) {
            Some(window) => window.image().save(path).expect("the picture can be saved"),
            None => eprintln!("{name}: the window is not open"),
        }
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let folder = PathBuf::from(arguments.next().expect("an output folder"));
    std::fs::create_dir_all(&folder).unwrap();
    let data_dir = PathBuf::from(arguments.next().expect("a data folder"));
    let scale = arguments.next().and_then(|scale| scale.parse().ok()).unwrap_or(1.0);
    let mut stage = Stage::new(&data_dir, &folder, scale);
    stage.settle();
    stage.save(WindowKey::Main, "accounts");
    menus(&mut stage);
    dialogs(&mut stage);
    pages(&mut stage);
    settings(&mut stage);
}

fn settings(stage: &mut Stage) {
    for (name, section) in [
        ("s_0_general", Section::General),
        ("s_5_donations", Section::Donations),
    ] {
        stage.app.pages.settings.open(section);
        stage.page_picture(name, Page::Settings);
    }
}

fn pages(stage: &mut Stage) {
    ram::say!("[INFO] UI ready");
    ram::say!("[INFO] Cookie validation on startup is turned off.");
    ram::say!("[WARNING] Chromium status check failed: CHROMIUM_STATUS_FAILED: ConnectionError: offline reference run");
    ram::say!("[SUCCESS] Launched Account1");
    ram::say!("[ERROR] Something did not work");
    ram::say!("A line without a level");
    stage.page_picture("p_autorejoin_rows", Page::AutoRejoin);
    stage.press(WindowKey::Main, pos2(275.0, 84.0), PointerButton::Secondary);
    stage.save(WindowKey::Main, "m_ar");
    stage.click(500.0, 20.0);
    stage.page_picture("page5", Page::Console);

    stage.page_picture("page2", Page::AntiAfk);
    stage.app.pages.anti_afk.countdown = Some("Anti-AFK Maintenance in 30s".into());
    stage.settle();
    stage.save(WindowKey::MouseNote, "mouse_note");
    stage.app.pages.anti_afk.countdown = None;
    stage.click(323.0, 183.0);
    stage.save(WindowKey::Main, "p_afk_recording");
    let key = KeyInput { name: "f8".into(), pressed: true, ..KeyInput::default() };
    assert!(stage.app.key(WindowKey::Main, &key));
    stage.settle();
    stage.save(WindowKey::Main, "p_afk_recorded");

    stage.page_picture("page3", Page::MultiRoblox);
    stage.page_picture("page8", Page::Headless);
    stage.app.set_auto_hide(&["Account2".into()], true);
    stage.settle();
    stage.save(stage.dialog(), "e_headless_off");
    stage.app.news(stage.dialog(), WindowNews::CloseRequested);
    stage.dialog_picture("autohide_add", App::ask_for_auto_hide);
    stage.app.core.save_setting("headless_auto_hide_accounts", vec!["Account2", "Account3"]);
    stage.settle();
    stage.save(WindowKey::Main, "p_headless_rows");
    stage.press(WindowKey::Main, pos2(275.0, 145.0), PointerButton::Secondary);
    stage.save(WindowKey::Main, "m_headless");
    stage.click(500.0, 20.0);
}

/// Opens the menus of the Accounts page.
fn menus(stage: &mut Stage) {
    let right = PointerButton::Secondary;
    let left = PointerButton::Primary;
    for (name, x, y, button) in [
        ("m_account", 260.0, 192.0, right),
        ("m_account_invalid", 260.0, 444.0, right),
        ("m_recent", 480.0, 345.0, right),
        ("m_group", 230.0, 120.0, right),
        ("m_nav", 80.0, 106.0, right),
        ("m_page", 80.0, 400.0, right),
        ("m_split0", 298.0, 492.0, left),
        ("m_split1", 618.0, 249.0, left),
        ("m_split2", 618.0, 492.0, left),
    ] {
        stage.press(WindowKey::Main, pos2(x, y), button);
        stage.save(WindowKey::Main, name);
        stage.click(500.0, 20.0);
    }
}

fn dialogs(stage: &mut Stage) {
    for (account, place_id) in [("Account1", "10449761463"), ("Account3", "333")] {
        let config = Config { place_id: place_id.into(), ..Config::default() };
        stage.app.save_rejoin(&[account.into()], &config);
    }
    stage.dialog_picture("import_cookie", |app| app.core.open(ImportCookies::default()));
    stage.dialog_picture("add_js", |app| app.core.open(Javascript::default()));
    stage.dialog_picture("import_userpass", |app| app.core.open(ImportPasswords::default()));
    stage.dialog_picture("edit_note", |app| {
        app.core.open(Note::new("Edit note for 'Account1'", "Main".into(), |_, _| {}));
    });
    stage.dialog_picture("creator_basic", |app| app.core.open(AccountCreator::default()));
    stage.dialog_picture("private_servers", |app| {
        let dialog = PrivateServers::new(&app.core, Some("Account1"));
        app.core.open(dialog);
    });
    stage.dialog_picture("games_grid", |app| {
        let dialog = GamesSelector::new(&mut app.core);
        app.core.open(dialog);
    });
    for (name, notes) in [("update_plain", ""), ("update_notes", "## What is new\n- Faster startup\n- Theme fixes\n- Bug fixes for Auto-Rejoin")] {
        let release = Release { version: "2.8.0".into(), notes: notes.into() };
        stage.dialog_picture(name, |app| app.core.open(Update::new(release)));
    }
    stage.dialog_picture("ar_add", |app| app.ask_for_rejoin_accounts());
    stage.dialog_picture("ar_edit", |app| app.ask_to_change_rejoin("Account1"));
    stage.dialog_picture("e_warning", |app| {
        app.core.open(Message::warning("No Selection", "Select at least one account from the list."));
    });
    stage.dialog_picture("e_info", |app| app.core.open(Message::information("Account Creator", "Created 2/2 account(s).")));
    stage.dialog_picture("e_error", |app| app.core.open(Message::error("Error", "Something did not work.")));
    stage.dialog_picture("e_operation", |app| {
        let failure = Failure::new("COOKIE_INVALID", "Cookie Is Invalid", "Roblox did not accept the cookie.")
            .detail("Roblox answered with 401.")
            .retryable();
        app.core.open(Message::failure(&failure));
    });
    stage.dialog_picture("i_newgroup", |app| {
        app.core.open(Input::new("New Group", "Group name:", "", |_, _| {}));
    });
    stage.dialog_picture("i_switchenc", |app| {
        let options = vec!["Hardware".to_owned(), "Password".to_owned(), "None".to_owned()];
        app.core.open(Choice::new("Switch Encryption", "Encryption method:", options, 0, |_, _| {}));
    });
}
