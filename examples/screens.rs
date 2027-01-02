//! Draws the windows of the program without a screen and saves them as pictures.
//!
//! ```text
//! cargo run --release --example screens -- <output folder> <data folder> [scale] [part]...
//! ```
//!
//! Without the names of parts everything is drawn.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::thread;

use egui::{Event, Modifiers, PointerButton, Vec2, pos2, vec2};
use ram::accounts::store::AccountStore;
use ram::core::Failure;
use ram::core::language::{self, Language};
use ram::features::auto_rejoin::Config;
use ram::features::bitwarden::Login;
use ram::features::client_list::Client;
use ram::features::friends::{Doing, Friend};
use ram::features::games::Game;
use ram::features::presets::Preset;
use ram::features::same_server::{Doing as Work, Progress, Stage as Way};
use ram::features::schedule::Entry;
use ram::features::updater::Release;
use ram::platform::process::Identity;
use ram::roblox::launch::Destination;
use ram::ui::app::App;
use ram::ui::dialogs::{
    BitwardenLogins, Choice, Friends, GamesSelector, ImportCookies, ImportPasswords, Input, Javascript, Message, Note,
    PrivateServers, Update,
};
use ram::ui::headless::{Headless, Stage};
use ram::ui::host::Shell;
use ram::ui::pages::Page;
use ram::ui::pages::accounts::JoinMode;
use ram::ui::pages::settings::Section;
use ram::ui::raster::Backdrop;
use ram::ui::recorder::KeyInput;
use ram::ui::style::{Interface, style};
use ram::ui::unlock::{PASSWORD, Unlock};
use ram::ui::window::{WindowKey, WindowNews};

struct Pictures {
    stage: Stage,
    scale: f32,
    folder: PathBuf,
}

impl Deref for Pictures {
    type Target = Stage;

    fn deref(&self) -> &Stage {
        &self.stage
    }
}

impl DerefMut for Pictures {
    fn deref_mut(&mut self) -> &mut Stage {
        &mut self.stage
    }
}

impl Pictures {
    fn page_picture(&mut self, name: &str, page: Page) {
        self.app.open_page(page);
        self.settle();
        self.save(WindowKey::Main, name);
    }

    fn open_dialog_picture(&self, name: &str) {
        self.save(self.dialog(), name);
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

    /// A section of the settings in its whole length.
    fn section_picture(&mut self, name: &str) {
        const CONTENT: Vec2 = vec2(333.0, 1600.0);
        const EDGE: Vec2 = vec2(288.0, 32.0);
        self.app.news(WindowKey::Main, WindowNews::Resized(EDGE + CONTENT));
        self.settle();
        let picture = self.windows[&WindowKey::Main].image();
        let [left, top, width, height] = [EDGE.x, EDGE.y, CONTENT.x, CONTENT.y].map(|side| (side * self.scale) as u32);
        let picture = image::imageops::crop_imm(&picture, left, top, width, height).to_image();
        picture.save(self.folder.join(format!("{name}.png"))).expect("the picture can be saved");
        self.app.news(WindowKey::Main, WindowNews::Resized(vec2(760.0, 520.0)));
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
    let parts: Vec<String> = arguments.collect();
    let store = AccountStore::open(&data_dir, None).expect("the data folder can be opened");
    let mut app = App::new(&data_dir, store.into(), || {});
    // For texts that are longer than the English ones.
    if let Ok(saved) = std::env::var("PICTURES_LANGUAGE") {
        app.core.save_setting(Language::SETTING, saved);
        app.set_language(Language::load(&app.core.settings));
    }
    language::collect_missing();
    let mut stage = Pictures { stage: Stage::new(app, scale), scale, folder };
    stage.settle();
    for (name, draw) in [
        ("accounts", accounts as fn(&mut Pictures)),
        ("dialogs", dialogs),
        ("pages", pages),
        ("general", general),
        ("roblox", roblox),
        ("themes", themes),
        ("misc", misc),
        ("developer", developer),
        ("modern", modern),
        ("modern_dialogs", modern_dialogs),
        ("previews", previews),
        ("setup", setup),
    ] {
        // The pictures the program contains are only made when they are asked for.
        let is_extra = matches!(name, "previews" | "setup");
        if parts.is_empty() && !is_extra || parts.iter().any(|part| part == name) {
            draw(&mut stage);
        }
    }
    // In another language than English it tells what was not translated. Names are among them.
    if language::current() != Language::English {
        println!("{}", language::missing().join("\n"));
    }
}

fn general(stage: &mut Pictures) {
    stage.app.pages.settings.open(Section::General);
    stage.page_picture("s_0_general", Page::Settings);
    stage.section_picture("s_0_general_full0");
}

fn roblox(stage: &mut Pictures) {
    stage.app.pages.settings.open(Section::Roblox);
    stage.page_picture("s_1_roblox", Page::Settings);
    stage.wait(|app| !app.pages.settings.roblox.editor.is_busy());
    stage.section_picture("r_loaded_full");
    stage.scroll((460.0, 60.0), -100.0);
    stage.save(WindowKey::Main, "r_loaded");
    stage.click((400.0, 270.0));
    stage.save(WindowKey::Main, "r_selected");
    stage.write((400.0, 115.0), "zzz");
    stage.save(WindowKey::Main, "r_nothing");
    stage.write((400.0, 115.0), "sens");
    stage.save(WindowKey::Main, "r_search");
    for key in ["rename_roblox_windows", "optimize_roblox_ram", "roblox_limits"] {
        stage.app.core.save_setting(key, true);
    }
    stage.scroll((460.0, 60.0), 100.0);
    stage.save(WindowKey::Main, "r_on_top");
    stage.scroll((460.0, 60.0), -300.0 / 48.0);
    stage.save(WindowKey::Main, "r_on_mid");
}

fn pages(stage: &mut Pictures) {
    ram::say!("[INFO] UI ready");
    ram::say!("[INFO] Cookie validation on startup is turned off.");
    ram::say!("[WARNING] Chromium status check failed: CHROMIUM_STATUS_FAILED: ConnectionError: offline reference run");
    ram::say!("[SUCCESS] Launched Account1");
    ram::say!("[ERROR] Something did not work");
    ram::say!("A line without a level");
    stage.page_picture("p_autorejoin_rows", Page::AutoRejoin);
    stage.press(WindowKey::Main, (275.0, 84.0), PointerButton::Secondary);
    stage.save(WindowKey::Main, "m_ar");
    stage.click((500.0, 20.0));
    stage.page_picture("page5", Page::Console);

    stage.page_picture("page2", Page::AntiAfk);
    stage.dialog_picture("afk_accounts", App::ask_for_anti_afk_accounts);
    stage.app.pages.anti_afk.countdown = Some("Anti-AFK Maintenance in 30s".into());
    stage.settle();
    stage.save(WindowKey::MouseNote, "mouse_note");
    stage.app.pages.anti_afk.countdown = None;
    stage.click((323.0, 183.0));
    stage.save(WindowKey::Main, "p_afk_recording");
    let key = KeyInput { name: "f8".into(), pressed: true, ..KeyInput::default() };
    assert!(stage.app.key(WindowKey::Main, &key));
    stage.settle();
    stage.save(WindowKey::Main, "p_afk_recorded");

    stage.page_picture("page3", Page::MultiRoblox);
    clients(stage, "clients");
    stage.page_picture("page8", Page::Headless);
    stage.app.set_auto_hide(&["Account2".into()], true);
    stage.settle();
    let dialog = stage.dialog();
    stage.save(dialog, "e_headless_off");
    stage.app.news(dialog, WindowNews::CloseRequested);
    stage.dialog_picture("autohide_add", App::ask_for_auto_hide);
    stage.app.core.save_setting("headless_auto_hide_accounts", vec!["Account2", "Account3"]);
    stage.settle();
    stage.save(WindowKey::Main, "p_headless_rows");
    stage.press(WindowKey::Main, (275.0, 145.0), PointerButton::Secondary);
    stage.save(WindowKey::Main, "m_headless");
    stage.click((500.0, 20.0));
}

/// The Clients page without and with invented clients.
fn clients(stage: &mut Pictures, name: &str) {
    stage.page_picture(&format!("{name}_empty"), Page::Clients);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let accounts = stage.app.core.store.accounts();
    let client = |index: usize, minutes: u64, memory_mb: f64, cpu_percent: f64| {
        let account = accounts.get(index).cloned().unwrap_or_default();
        let created = (now - minutes * 60 + 11_644_473_600) * 10_000_000;
        let identity = Identity { pid: 100 + index as u32, created };
        let graphics_mb = (index < 2).then_some(612.0 - 90.0 * index as f64);
        let ping = (index < 2).then_some(38 + 9 * index as u32);
        Client { identity, user_id: account.user_id, username: account.username, memory_mb, cpu_percent, graphics_mb, ping }
    };
    let list = vec![client(0, 135, 812.0, 4.2), client(1, 42, 640.0, 3.1), client(900, 7, 455.0, 1.4)];
    stage.app.pages.clients.set(list);
    stage.settle();
    stage.save(WindowKey::Main, name);
}

/// The Accounts page and its menus.
fn accounts(stage: &mut Pictures) {
    stage.save(WindowKey::Main, "accounts");
    let right = PointerButton::Secondary;
    let left = PointerButton::Primary;
    for (name, x, y, button) in [
        ("m_account", 260.0, 192.0, right),
        ("m_account_invalid", 260.0, 444.0, right),
        ("m_recent", 640.0, 345.0, right),
        ("m_group", 230.0, 120.0, right),
        ("m_nav", 80.0, 106.0, right),
        ("m_page", 80.0, 400.0, right),
        ("m_split0", 438.0, 492.0, left),
        ("m_split1", 738.0, 249.0, left),
        ("m_split2", 738.0, 492.0, left),
    ] {
        stage.press(WindowKey::Main, (x, y), button);
        stage.save(WindowKey::Main, name);
        stage.click((500.0, 20.0));
    }
    favorites(stage, "m_favorites", (721.0, 107.0));
    presets(stage, "m_presets", (738.0, 249.0), (640.0, 401.0));
    together(stage, "together", (500.0, 460.0), (300.0, 200.0));
    join_modes(stage, "join");
}

/// Draws a frame over several accounts and shows the boxes. Both points are in the list.
fn together(stage: &mut Pictures, name: &str, from: (f32, f32), to: (f32, f32)) {
    let button = |pos: (f32, f32), pressed| Event::PointerButton {
        pos: pos.into(),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    stage.frame(WindowKey::Main, &[Event::PointerMoved(from.into())]);
    stage.frame(WindowKey::Main, &[button(from, true)]);
    stage.frame(WindowKey::Main, &[Event::PointerMoved(to.into())]);
    stage.frame(WindowKey::Main, &[]);
    stage.save(WindowKey::Main, &format!("{name}_frame"));
    stage.frame(WindowKey::Main, &[button(to, false)]);
    stage.settle();
    stage.save(WindowKey::Main, name);
    stage.app.pages.accounts.ticking = true;
    stage.settle();
    stage.save(WindowKey::Main, &format!("{name}_boxes"));
    stage.app.pages.accounts.ticking = false;
    stage.settle();
    stage.dialog_picture(&format!("{name}_connect"), App::ask_to_connect);
    same_server(stage, name);
}

/// The window that shows how accounts get into the same server, on the way and at the end.
fn same_server(stage: &mut Pictures, name: &str) {
    let names = stage.app.core.store.names();
    let ways = [Way::Together, Way::Together, Way::Loading, Way::Elsewhere, Way::Together, Way::Waiting, Way::Unknown];
    let accounts: Vec<(String, Way)> = names.into_iter().zip(ways).collect();
    let progress = Progress { accounts: accounts.clone(), attempt: 2, tries: 4, doing: Work::Checking };
    stage.app.core.same_server.show(progress);
    stage.dialog_picture(&format!("{name}_same_server"), App::show_same_server);
    let accounts = accounts.into_iter().map(|(name, _)| (name, Way::Together)).collect();
    let doing = Work::Ended("All 7 accounts are in the same server.".into());
    stage.app.core.same_server.show(Progress { accounts, attempt: 2, tries: 4, doing });
    stage.dialog_picture(&format!("{name}_same_server_done"), App::show_same_server);
}

/// The button that joins, with everything it can do.
fn join_modes(stage: &mut Pictures, name: &str) {
    for mode in JoinMode::ALL.into_iter().rev() {
        stage.app.core.save_setting(JoinMode::SETTING, mode.key());
        stage.settle();
        if mode != JoinMode::Place {
            stage.save(WindowKey::Main, &format!("{name}_{}", mode.key()));
        }
    }
}

/// The menu of the heart without and with favorites, and their windows.
fn favorites(stage: &mut Pictures, name: &str, heart: (f32, f32)) {
    let menu = |stage: &mut Pictures, name: &str| {
        stage.press(WindowKey::Main, heart, PointerButton::Primary);
        stage.save(WindowKey::Main, name);
        stage.click((500.0, 20.0));
    };
    menu(stage, &format!("{name}_empty"));
    stage.dialog_picture(&format!("{name}_save"), App::ask_to_save_game);
    let game = |place_id: &str, name: &str, custom_name: &str, private_server: &str| Game {
        place_id: place_id.into(),
        name: name.into(),
        custom_name: custom_name.into(),
        private_server: private_server.into(),
        ..Game::default()
    };
    let saved = [
        game("4924922222", "Brookhaven RP", "", ""),
        game("920587237", "Adopt Me!", "Pet farm with friends", "code"),
        game("2753915549", "Blox Fruits", "Main grind", ""),
    ];
    for game in saved.clone() {
        stage.app.core.favorites.add(game).unwrap();
    }
    stage.settle();
    stage.save(WindowKey::Main, &format!("{name}_saved"));
    menu(stage, name);
    stage.dialog_picture(&format!("{name}_all"), App::open_favorites);
    let renamed = saved[2].clone();
    stage.dialog_picture(&format!("{name}_rename"), |app| app.ask_to_rename_favorite(renamed));
    for game in saved {
        stage.app.remove_favorite(&game);
    }
    stage.settle();
}

/// The menu of the button that joins, with two presets.
fn presets(stage: &mut Pictures, name: &str, button: (f32, f32), entry: (f32, f32)) {
    let names: Vec<String> = stage.app.core.store.accounts().into_iter().map(|account| account.username).collect();
    for (name, count, place_id) in [("Pet farm", 3, "920587237"), ("Trading", 2, "4924922222")] {
        let accounts = names.iter().take(count).cloned().collect();
        let preset = Preset { name: name.into(), accounts, place_id: place_id.into(), ..Preset::default() };
        stage.app.core.presets.save(preset).unwrap();
    }
    stage.press(WindowKey::Main, button, PointerButton::Primary);
    stage.frame(WindowKey::Main, &[Event::PointerMoved(entry.into())]);
    stage.settle();
    stage.save(WindowKey::Main, name);
    stage.click((500.0, 20.0));
    stage.dialog_picture(&format!("{name}_save"), App::ask_to_save_preset);

    let entry = |preset: &str, days, start, stop| Entry { preset: preset.into(), on: true, days, start, stop };
    let week = [true, true, true, true, true, false, false];
    let entries = vec![entry("Pet farm", [true; 7], 22 * 60, Some(6 * 60)), entry("Trading", week, 18 * 60 + 30, None)];
    stage.app.core.schedule.change(|saved| *saved = entries).unwrap();
    stage.dialog_picture(&format!("{name}_schedule"), App::open_schedule);

    // Nobody has these names, so the first launch fails without the internet and the second one waits.
    let launcher = stage.app.core.launcher.clone();
    stage.app.core.settings.save("launch_delay_seconds", 300).unwrap();
    let names = ["-".to_owned(), "-".to_owned()];
    let batch = launcher.clone();
    let batch = thread::spawn(move || batch.launch_all("launch", "Launched", &names, &Destination::default()));
    while !launcher.is_busy() {
        thread::yield_now();
    }
    stage.press(WindowKey::Main, button, PointerButton::Primary);
    stage.settle();
    stage.save(WindowKey::Main, &format!("{name}_stop"));
    stage.click((500.0, 20.0));
    launcher.stop_batches();
    let _ = batch.join();
    // The settings are drawn later.
    stage.app.core.settings.save("launch_delay_seconds", 0.5).unwrap();
}

fn dialogs(stage: &mut Pictures) {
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
    stage.dialog_picture("private_servers", |app| {
        let dialog = PrivateServers::new(&app.core, Some("Account1"));
        app.core.open(dialog);
    });
    stage.dialog_picture("bitwarden", |app| {
        let entry = |title: &str, username: &str| Login {
            title: title.into(),
            username: username.into(),
            password: "x".into(),
        };
        let first = app.core.store.names().remove(0);
        let logins = vec![entry("Roblox", &first), entry("Roblox main", "OtherMain"), entry("roblox.com", "SpareOne")];
        app.core.open(BitwardenLogins::new(logins));
    });
    stage.dialog_picture("password", |app| {
        app.core.open(Input::new("Open Bitwarden", "Master password, it is not saved:", "example", |_, _| {}).secret());
    });
    stage.dialog_picture("friends", |app| {
        let friend = |name: &str, display_name: &str, doing, game: &str| Friend {
            name: name.into(),
            display_name: display_name.into(),
            doing,
            game: game.into(),
        };
        let friends = vec![
            friend("builder_ada", "Ada", Doing::Playing, "Blox Fruits"),
            friend("KiteFlyer22", "KiteFlyer22", Doing::Playing, "Brookhaven RP"),
            friend("quiet_moon", "Moon", Doing::Hidden, ""),
            friend("PaperBoat", "PaperBoat", Doing::Online, ""),
            friend("old_robot", "Robot", Doing::Offline, ""),
        ];
        app.core.open(Friends::with("Account1", friends));
    });
    stage.dialog_picture("games_grid", |app| {
        let dialog = GamesSelector::new(&mut app.core);
        app.core.open(dialog);
    });
    for (name, notes) in [
        ("update_plain", ""),
        ("update_notes", "## What is new\n- Faster startup\n- Theme fixes\n- Bug fixes for Auto-Rejoin"),
    ] {
        let release = Release { version: "2.8.0".into(), notes: notes.into() };
        stage.dialog_picture(name, |app| app.core.open(Update::new(release)));
    }
    stage.dialog_picture("ar_add", |app| app.ask_for_rejoin_accounts());
    stage.dialog_picture("ar_edit", |app| app.ask_to_change_rejoin("Account1"));
    stage.dialog_picture("e_warning", |app| {
        app.core.open(Message::warning("No Selection", "Select at least one account from the list."));
    });
    stage.dialog_picture("e_info", |app| {
        app.core.open(Message::information("Export Done", "Exported 2 account(s)."))
    });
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

fn themes(stage: &mut Pictures) {
    stage.app.pages.settings.open(Section::Themes);
    stage.page_picture("t_default", Page::Settings);
    stage.scroll((460.0, 300.0), -5.0);
    stage.save(WindowKey::Main, "t_middle");
    stage.scroll((460.0, 300.0), -50.0);
    stage.save(WindowKey::Main, "t_bottom");
    stage.scroll((460.0, 300.0), 50.0);
    stage.click((335.0, 126.0));
    stage.save(WindowKey::Main, "t_new");
    stage.app.save_theme(None, |_| {});
    stage.settle();
    stage.open_dialog_picture("t_d_save");
    let dialog = stage.dialog();
    stage.app.news(dialog, WindowNews::CloseRequested);
    stage.settle();
    stage.app.rename_theme();
    stage.settle();
    stage.open_dialog_picture("t_d_unsaved");
    let dialog = stage.dialog();
    stage.app.news(dialog, WindowNews::CloseRequested);
    stage.settle();
    stage.app.edit_theme(|draft| draft.set_color(ram::theme::Role::Accent, ram::theme::Rgb(0xFA, 0x45, 0x70)));
    stage.save(WindowKey::Main, "t_accent");
    stage.click((400.0, 330.0));
    stage.scroll((460.0, 300.0), -6.0);
    stage.save(WindowKey::Main, "t_scrolled");
    stage.dialog_picture("t_d_color", |app| {
        let color = ram::theme::Rgb(0xFA, 0x45, 0x70);
        app.core.open(ram::ui::dialogs::ColorPicker::new("Choose Accent", color, |_, _| {}));
    });
}

fn misc(stage: &mut Pictures) {
    stage.app.pages.settings.open(Section::Misc);
    stage.page_picture("s_3_misc", Page::Settings);
    let folder = tempfile::tempdir().unwrap();
    stage.app.core.auto_backup.turn_on(folder.path(), "only for pictures").unwrap();
    stage.settle();
    stage.section_picture("s_3_misc_backup");
    stage.app.core.auto_backup.turn_off().unwrap();
    stage.dialog_picture("i_switchenc", App::ask_for_encryption);
    stage.dialog_picture("q_wipe", App::ask_to_wipe);
}

/// The pages in the modern interface.
fn modern(stage: &mut Pictures) {
    stage.app.set_interface(Interface::Modern);
    stage.page_picture("n_accounts", Page::Accounts);
    let right = PointerButton::Secondary;
    let left = PointerButton::Primary;
    for (name, x, y, button) in [
        ("n_m_account", 360.0, 180.0, right),
        ("n_m_recent", 594.0, 578.0, left),
        ("n_m_join", 964.0, 578.0, left),
        ("n_m_add", 950.0, 102.0, left),
    ] {
        stage.press(WindowKey::Main, (x, y), button);
        stage.save(WindowKey::Main, name);
        stage.click((480.0, 20.0));
    }
    join_modes(stage, "n_join");
    favorites(stage, "n_m_favorites", (554.0, 578.0));
    presets(stage, "n_m_presets", (964.0, 578.0), (900.0, 403.0));
    // A frame over several cards.
    together(stage, "n_several", (600.0, 495.0), (420.0, 240.0));
    stage.page_picture("n_rejoin_empty", Page::AutoRejoin);
    stage.page_picture("n_headless_empty", Page::Headless);
    let names: Vec<String> = stage.app.core.store.accounts().into_iter().map(|account| account.username).collect();
    for (name, place_id) in names.iter().zip(["2753915549", "920587237", "4924922222"]) {
        stage.app.save_rejoin(std::slice::from_ref(name), &Config { place_id: place_id.into(), ..Config::default() });
    }
    stage.app.core.save_setting("headless_auto_hide_accounts", names[..names.len().min(9)].to_vec());
    stage.page_picture("n_rejoin", Page::AutoRejoin);
    stage.page_picture("n_headless", Page::Headless);
    ram::say!("[INFO] UI ready");
    ram::say!("[SUCCESS] Launched NovaBuilder");
    ram::say!("[WARNING] The cookie of RustyComet is not valid");
    ram::say!("[ERROR] Something did not work");
    clients(stage, "n_clients");
    stage.page_picture("n_console", Page::Console);
    stage.page_picture("n_afk", Page::AntiAfk);
    stage.page_picture("n_multi", Page::MultiRoblox);
    for (name, section) in [
        ("n_general", Section::General),
        ("n_roblox", Section::Roblox),
        ("n_themes", Section::Themes),
        ("n_misc", Section::Misc),
        ("n_developer", Section::Developer),
    ] {
        stage.app.pages.settings.open(section);
        stage.page_picture(name, Page::Settings);
        stage.wait(|app| !app.pages.settings.roblox.editor.is_busy());
        stage.scroll((600.0, 300.0), -50.0);
        stage.save(WindowKey::Main, &format!("{name}_end"));
        stage.scroll((600.0, 300.0), 50.0);
    }
    stage.app.pages.settings.open(Section::Themes);
    stage.app.edit_theme(|draft| draft.set_color(ram::theme::Role::Accent, ram::theme::Rgb(0xFA, 0x45, 0x70)));
    stage.page_picture("n_themes_changed", Page::Settings);
    stage.app.revert_theme();
    stage.app.pages.anti_afk.config.enabled = true;
    stage.app.pages.anti_afk.config.only_chosen = true;
    stage.app.pages.anti_afk.config.accounts = names.iter().take(3).cloned().collect();
    stage.page_picture("n_afk_on", Page::AntiAfk);
    stage.dialog_picture("n_afk_accounts", App::ask_for_anti_afk_accounts);
    // The smallest window, and pages in their own one.
    stage.app.news(WindowKey::Main, WindowNews::Resized(vec2(900.0, 560.0)));
    for page in [Page::AutoRejoin, Page::AntiAfk, Page::MultiRoblox, Page::Headless, Page::Settings, Page::Console] {
        stage.page_picture(&format!("n_small_{page:?}"), page);
    }
    for page in [Page::AutoRejoin, Page::Headless, Page::MultiRoblox, Page::Settings] {
        stage.app.detach(page);
        stage.app.news(WindowKey::Page(page), WindowNews::Resized(vec2(480.0, 400.0)));
        stage.settle();
        stage.save(WindowKey::Page(page), &format!("n_own_{page:?}"));
    }
    stage.app.news(WindowKey::Main, WindowNews::Resized(vec2(1000.0, 620.0)));
    stage.app.core.save_setting("narrow_menu", true);
    stage.page_picture("n_narrow", Page::Accounts);
    stage.app.core.save_setting("narrow_menu", false);
    stage.app.set_interface(Interface::Classic);
    stage.settle();
}

/// The small windows in the modern interface.
fn modern_dialogs(stage: &mut Pictures) {
    stage.app.set_interface(Interface::Modern);
    stage.settle();
    dialogs(stage);
    stage.dialog_picture("autohide_add", App::ask_for_auto_hide);
    stage.dialog_picture("t_d_color", |app| {
        let color = ram::theme::Rgb(0xFA, 0x45, 0x70);
        app.core.open(ram::ui::dialogs::ColorPicker::new("Choose Accent", color, |_, _| {}));
    });
    stage.dialog_picture("q_wipe", App::ask_to_wipe);
    stage.app.set_interface(Interface::Classic);
    stage.settle();
}

/// The pictures of the interfaces the user can choose from, see `tools/previews.sh`.
fn previews(stage: &mut Pictures) {
    for (interface, size) in [(Interface::Classic, vec2(836.0, 520.0)), (Interface::Modern, vec2(900.0, 560.0))] {
        stage.app.set_interface(interface);
        stage.app.news(WindowKey::Main, WindowNews::Resized(size));
        stage.settle();
        stage.save(WindowKey::Main, &interface.name().to_lowercase());
    }
}

/// The first start, with an empty data folder, and the password window.
fn setup(pictures: &mut Pictures) {
    for interface in Interface::ALL {
        let data_dir = tempfile::tempdir().unwrap();
        let store = AccountStore::open(data_dir.path(), None).expect("the data folder can be opened");
        let mut app = App::new(data_dir.path(), store.into(), || {});
        app.core.appearance.set_interface(interface);
        let stage = Stage::new(app, pictures.scale);
        let mut stage = Pictures { stage, scale: pictures.scale, folder: pictures.folder.clone() };
        let name = interface.name().to_lowercase();
        stage.settle();
        stage.save(WindowKey::Main, &format!("{name}_1_interface"));
        stage.app.choose_interface(interface);
        stage.settle();
        stage.save(WindowKey::Main, &format!("{name}_2_encryption"));
        // Continue, the password is the first choice.
        let right = stage.windows[&WindowKey::Main].image().dimensions();
        let corner = vec2(right.0 as f32, right.1 as f32) / stage.scale;
        stage.click(corner.to_pos2() - vec2(90.0, 50.0));
        stage.save(WindowKey::Main, &format!("{name}_3_password"));
        password_pictures(&stage, &name, data_dir.path());
    }
}

/// The password window, a wrong answer and the window about a forgotten password.
fn password_pictures(pictures: &Pictures, name: &str, data_dir: &Path) {
    let mut unlock = Unlock::new(data_dir.to_owned(), || {});
    let mut windows: HashMap<WindowKey, Headless> = HashMap::new();
    let (ctx, _) = ram::ui::new_context();
    let mut draw = |unlock: &mut Unlock, key: WindowKey, events: Vec<Event>| {
        for events in events.into_iter().map(|event| vec![event]).chain([Vec::new(), Vec::new()]) {
            for spec in unlock.windows(&ctx) {
                let window = windows.entry(spec.key).or_insert_with(|| Headless::new(spec.size, pictures.scale));
                window.resize(spec.size);
                window.run(if spec.key == key { events.clone() } else { Vec::new() }, |ui| unlock.show(spec.key, ui));
                window.skip_time(1.0);
                window.paint(Backdrop::Color(style().solid_bg));
            }
        }
        // The size of the newest window, for the next click.
        unlock.windows(&ctx).last().map(|spec| spec.size).unwrap_or_default()
    };
    let click = |pos| {
        let button =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        vec![Event::PointerMoved(pos), button(true), button(false)]
    };
    let question = WindowKey::Dialog(2);
    let mut size = draw(&mut unlock, PASSWORD, Vec::new());
    size.y -= 40.0;
    draw(&mut unlock, PASSWORD, click(pos2(60.0, if name == "modern" { size.y } else { 98.0 })));
    windows[&PASSWORD].image().save(pictures.folder.join(format!("{name}_password.png"))).unwrap();
    windows[&question].image().save(pictures.folder.join(format!("{name}_forgot.png"))).unwrap();
}

fn developer(stage: &mut Pictures) {
    stage.app.pages.settings.open(Section::Developer);
    stage.page_picture("s_4_developer", Page::Settings);
}
