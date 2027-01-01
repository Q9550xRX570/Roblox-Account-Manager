//! Starts the program.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::{Arc, OnceLock};

use ram::accounts::AccountStore;
use ram::accounts::store::StartupError;
use ram::core::paths::{self, DATA_DIR_ENV, Locations};
use ram::core::{APP_VERSION, Settings, format};
use ram::features::{diagnostics, instance, start_request, updater};
use ram::platform;
use ram::say;
use ram::ui::app::{App, Tasks};
use ram::ui::host;
use ram::ui::program::{self, End, Program};
use ram::ui::widgets::motion::Motion;

const ICON: &[u8] = include_bytes!("../assets/icon.ico");

fn main() -> ExitCode {
    let (mut arguments, folder) = paths::take_data_dir_argument(std::env::args_os().skip(1));
    let smoke_test = arguments.iter().any(|argument| argument == "--smoke-test");
    let is_restarted = arguments.iter().any(|argument| argument == instance::RESTARTED);
    let preset = start_request::take_argument(&mut arguments);
    arguments.retain(|argument| argument != "--smoke-test" && argument != instance::RESTARTED);

    let mut locations = Locations::from_system();
    if let Some(folder) = folder {
        locations.override_dir = Some(paths::absolute(paths::expand(&folder.to_string_lossy())));
    }
    match locations.check_choice() {
        Ok(None) => {}
        Ok(Some(text)) => {
            let text = format!(
                "The file that says which data folder you have chosen is damaged. Your accounts are not touched.\n\n\
                 {text}\n\nChoose your folder again in Settings > Misc."
            );
            platform::native_error("Data Folder Unknown", &text);
        }
        Err(problem) => {
            let text = format!(
                "The program cannot read which data folder you have chosen, so it opens none.\n\n\
                 Start it again in a moment.\n\n{problem}"
            );
            platform::native_error("Data Folder Unknown", &text);
            return ExitCode::FAILURE;
        }
    }
    let (data_dir, warning) = locations.initialize();
    paths::set_active(data_dir.clone());
    // Before anything else reads the files, some are moved away when they are not understood.
    if let Err(problem) = format::check(&data_dir) {
        let text = format!(
            "The saved data belongs to a newer version of the program. Nothing was changed.\n\n\
             Install the newest version:\n{}\n\n{problem}\nData folder: {}",
            updater::releases_page(),
            data_dir.display()
        );
        platform::native_error("Newer Version Needed", &text);
        return ExitCode::FAILURE;
    }
    let settings = Settings::new(&data_dir);
    diagnostics::install(settings.integer("log_retention_count", 20, 0..=1000));
    say!("[INFO] Roblox Account Manager {APP_VERSION}");
    if let Some(warning) = warning {
        say!("[WARNING] {warning}");
    }
    for line in program::describe(&settings) {
        say!("[INFO] {line}");
    }
    platform::set_program_id("q9550xrx570.robloxaccountmanager");

    let code = match run(&data_dir, &settings, smoke_test, is_restarted, preset.as_deref()) {
        Ok(End::Quit) => 0,
        Ok(End::Restart(forgets)) => restart(&arguments, &data_dir, forgets),
        Ok(End::Failed(error)) => {
            explain(&error);
            1
        }
        Err(error) => {
            let report = diagnostics::report_crash("Application startup or UI runtime", &error, true);
            let place = report.or_else(diagnostics::session_log_path).unwrap_or_default();
            let text =
                format!("The application encountered an unexpected error.\n\nCrash report:\n{}", place.display());
            platform::native_error("Roblox Account Manager Could Not Start", &text);
            1
        }
    };
    diagnostics::shutdown(code);
    ExitCode::from(code as u8)
}

fn run(
    data_dir: &Path,
    settings: &Settings,
    smoke_test: bool,
    is_restarted: bool,
    preset: Option<&str>,
) -> Result<End, String> {
    std::fs::create_dir_all(data_dir).map_err(|error| format!("{}: {error}", data_dir.display()))?;
    // Whichever copy works with the folder finds it there.
    if let Some(preset) = preset
        && let Err(error) = start_request::write(data_dir, preset)
    {
        say!("[ERROR] The preset of the shortcut cannot be started: {error}");
    }
    let instance = match instance::claim(data_dir, is_restarted) {
        instance::Claim::Free(instance) => instance,
        instance::Claim::Taken => {
            say!("[INFO] The program is open already, its window comes to the front.");
            return Ok(End::Quit);
        }
    };
    if settings.get("discord_webhook").is_some()
        && let Err(error) = settings.remove("discord_webhook")
    {
        say!("[WARNING] Could not clear old webhook settings: {error}");
    }
    diagnostics::set_startup_stage("initializing account manager");
    let store = match AccountStore::open(data_dir, None) {
        Ok(store) => Some(store),
        Err(StartupError::PasswordRequired) => None,
        Err(error) => return Ok(End::Failed(error)),
    };

    let tasks: Arc<OnceLock<Tasks>> = Arc::default();
    let hooked = tasks.clone();
    let event_loop = host::event_loop(move |message| {
        let is_shortcut = platform::keys::is_shortcut(message);
        if is_shortcut && let Some(tasks) = hooked.get() {
            tasks.post(App::arrange_windows);
        }
        is_shortcut
    })?;
    let motion = if !settings.flag("ui_animations", true) {
        Motion::Off
    } else if platform::shows_animations() {
        Motion::Full
    } else {
        Motion::Jump
    };
    let icon = std::fs::read(data_dir.join("icon.ico")).ok();
    let icon = icon.and_then(|bytes| image::load_from_memory(&bytes).ok()).or_else(|| image::load_from_memory(ICON).ok());
    let mut program = Program::new(data_dir, host::waker(&event_loop), tasks, store, smoke_test);
    if let Some(instance) = instance {
        program.listen(instance);
    }
    let (program, result) = host::run(event_loop, icon.map(|icon| icon.into_rgba8()), motion, program);
    let end = program.finish();
    result.map(|()| end)
}

fn explain(error: &StartupError) {
    let (code, title, text) = match error {
        StartupError::PasswordRequired => (
            "ACCOUNT_PASSWORD_REQUIRED",
            "Password Required",
            "A password is required to open the encrypted account data.",
        ),
        StartupError::WrongPassword(_) => (
            "ACCOUNT_PASSWORD_INVALID",
            "Invalid Password",
            "The password could not unlock the encrypted account data. Please try again.",
        ),
        StartupError::Hardware(_) => (
            "ACCOUNT_HARDWARE_DECRYPTION_FAILED",
            "Hardware Encryption Error",
            "The hardware-encrypted account data could not be opened on this computer. \
             The original file was not changed.",
        ),
        StartupError::Damaged(_) => (
            "ACCOUNT_DATA_INVALID",
            "Account Data Error",
            "The saved account data could not be loaded. The original file was not changed.",
        ),
    };
    say!("[ERROR] {code}: {error}");
    let mut text = format!("{text}\n\nError code: {code}");
    if let Some(report) = diagnostics::report_crash("Opening account data", &error.to_string(), true) {
        text += &format!("\n\nDetails were saved to:\n{}", report.display());
    }
    platform::native_error(title, &text);
}

/// Starts the program again, with this data folder or the one from the settings.
fn restart(arguments: &[OsString], data_dir: &Path, forgets_folder: bool) -> i32 {
    let started = std::env::current_exe().and_then(|program| {
        let mut command = Command::new(program);
        command.args(arguments).arg(instance::RESTARTED);
        if forgets_folder { command.env_remove(DATA_DIR_ENV) } else { command.env(DATA_DIR_ENV, data_dir) };
        command.spawn()
    });
    match started {
        Ok(_) => 0,
        Err(error) => {
            platform::native_error("Could Not Restart RAM", &format!("Open RAM again to continue.\n\n{error}"));
            1
        }
    }
}
