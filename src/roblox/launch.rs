//! Starting the Roblox client for an account.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::share_link;
use super::api;
use crate::accounts::encryption::random_bytes;
use crate::core::{Failure, Outcome, paths};
use crate::features::diagnostics::redact;
use crate::platform::process;
use crate::say;

/// Which program opens the game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launcher {
    /// `default`, `bloxstrap`, `fishstrap`, `froststrap`, `voidstrap`, `client` or `custom`
    pub kind: String,
    pub custom_path: String,
}

/// What to open. Without a place Roblox shows its home page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Destination {
    pub place_id: String,
    /// A link code, a VIP link or a share link.
    pub private_server: String,
    /// A specific server.
    pub job_id: String,
}

/// Identifies the client that was started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Started {
    pub tracker: String,
    /// Seconds since 1970.
    pub time: f64,
}

fn is_word(text: &str, extra: &str) -> bool {
    (1..=64).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// Reads the private server field. Fills in the place if the link names it.
fn read_private_server(target: &mut Destination, cookie: &str) -> Outcome<Option<String>> {
    let text = target.private_server.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let code = if text.chars().all(char::is_numeric) {
        text.to_owned()
    } else if let Some(found) = share_link::resolve(text, Some(cookie)) {
        if target.place_id.is_empty() {
            target.place_id = found.place_id;
        }
        say!("[INFO] Private server link code extracted");
        found.link_code
    } else {
        say!("[ERROR] Invalid private server input. Expected a numeric code, VIP URL, or share link.");
        return Err(Failure::new(
            "PRIVATE_SERVER_INVALID",
            "Invalid Private Server",
            "Could not parse the private server input.\n\nAccepted formats:\n- Numeric link code\n\
             - VIP URL with privateServerLinkCode\n- Roblox share URL",
        ));
    };
    let place_ok = target.place_id.is_empty() || is_digits(&target.place_id);
    if !is_word(&code, "-_") || !place_ok {
        return Err(Failure::new(
            "PRIVATE_SERVER_INVALID",
            "Invalid Private Server",
            "The private server link contains unexpected characters.",
        ));
    }
    Ok(Some(code))
}

fn is_digits(text: &str) -> bool {
    (1..=20).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn build_url(ticket: &str, time: u128, tracker: u64, target: &Destination, link_code: Option<&str>) -> String {
    let mut url = format!("roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{time}");
    if !target.place_id.is_empty() {
        url += &format!(
            "+placelauncherurl:https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestGameJob\
             &browserTrackerId={tracker}&placeId={}&isPlayTogetherGame=false",
            target.place_id
        );
        if let Some(code) = link_code {
            url += &format!("&linkCode={code}");
        } else if !target.job_id.is_empty() {
            url += &format!("&gameId={}", target.job_id);
        }
    }
    url + &format!("+browsertrackerid:{tracker}+robloxLocale:en_us+gameLocale:en_us")
}

/// Signs in and starts Roblox. Takes a few seconds because of the web requests.
pub fn launch(username: &str, cookie: &str, target: &Destination, launcher: &Launcher) -> Outcome<Started> {
    if username.trim().is_empty() {
        return Err(Failure::new(
            "ACCOUNT_MISSING",
            "Account Missing",
            "Select an account before launching Roblox.",
        ));
    }
    let mut target = Destination {
        place_id: target.place_id.trim().to_owned(),
        job_id: target.job_id.trim().to_owned(),
        private_server: target.private_server.trim().to_owned(),
    };
    if !target.place_id.is_empty() && !is_digits(&target.place_id) {
        return Err(Failure::new(
            "PLACE_ID_INVALID",
            "Invalid Place ID",
            "The Place ID can only contain digits.",
        ));
    }
    if !target.job_id.is_empty() && !is_word(&target.job_id, "-") {
        return Err(Failure::new(
            "JOB_ID_INVALID",
            "Invalid Job ID",
            "The Job ID can only contain letters, digits and dashes.",
        ));
    }

    say!("[INFO] Getting authentication ticket for {username}...");
    let ticket = api::auth_ticket(cookie)
        .inspect_err(|failure| say!("[ERROR] Failed to get authentication ticket: {}", failure.code))?;
    say!("[SUCCESS] Got authentication ticket!");

    let tracker = 1_000_000_000_000_000 + u64::from_le_bytes(random_bytes()) % 8_000_000_000_000_000;
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let home = target.place_id.is_empty() && target.private_server.is_empty();
    let link_code = read_private_server(&mut target, cookie)?;
    if home {
        say!("[INFO] Launching Roblox Home for {username}");
    } else {
        if target.place_id.is_empty() {
            say!("[ERROR] No Place ID provided.");
            return Err(Failure::new(
                "GAME_ID_MISSING",
                "Place ID Missing",
                "Enter a Place ID or a valid private-server link.",
            ));
        }
        say!("[INFO] Launching Roblox for {username}...");
        say!("[INFO] Place ID: {}", target.place_id);
        if let Some(code) = &link_code {
            say!("[INFO] Private server (link code: {code})");
        } else if !target.job_id.is_empty() {
            say!("[INFO] Job ID: {}", target.job_id);
        }
        say!("[INFO] Launcher: {}", launcher.kind);
    }
    open(&build_url(&ticket, time, tracker, &target, link_code.as_deref()), launcher)?;
    // Roblox may show a different tracker in its log. This one was given to the client,
    // so the client can be found again.
    Ok(Started { tracker: tracker.to_string(), time: time as f64 / 1000.0 })
}

fn start(program: &Path, arguments: &[&str]) -> Outcome {
    process::start_program(program, arguments).map_err(|error| start_failure(&error, false))
}

fn start_failure(error: &io::Error, by_link: bool) -> Failure {
    let detail = redact(&error.to_string());
    match error.kind() {
        io::ErrorKind::PermissionDenied => {
            say!("[ERROR] Roblox launch permission error: {detail}");
            return Failure::new(
                "LAUNCH_PERMISSION_DENIED",
                "Roblox Launch Blocked",
                "Windows denied permission to start the selected launcher.",
            )
            .detail(detail);
        }
        io::ErrorKind::NotFound => {
            say!("[ERROR] Roblox launcher file missing: {detail}");
            return Failure::new(
                "LAUNCHER_NOT_FOUND",
                "Roblox Launcher Not Found",
                "The selected Roblox launcher could not be found.",
            )
            .detail(detail);
        }
        _ => {}
    }
    say!("[ERROR] Failed to launch Roblox: {detail}");
    // No program is registered for the link.
    let missing_handler = matches!(
        error.raw_os_error().map(i32::cast_unsigned),
        Some(1155 | 0x8004_01F5 | 0x8007_0483)
    );
    if by_link && missing_handler {
        return Failure::new(
            "ROBLOX_PROTOCOL_UNAVAILABLE",
            "Roblox Link Handler Not Found",
            "Windows could not find an application to open roblox-player links.\n\n\
             In Settings > Roblox, select Roblox Client (direct .exe) or the launcher you have \
             installed. You can also reinstall Roblox from roblox.com to repair its link registration.",
        )
        .detail(detail);
    }
    Failure::new(
        "ROBLOX_LAUNCH_FAILED",
        "Roblox Could Not Start",
        "Windows could not start Roblox. Check the selected launcher and try again.",
    )
    .detail(detail)
}

fn open(url: &str, launcher: &Launcher) -> Outcome {
    match launcher.kind.as_str() {
        "default" => {
            process::open_link(url).map_err(|error| start_failure(&error, true))?;
            say!("[SUCCESS] Roblox launched successfully!");
        }
        "custom" => {
            let path = Path::new(launcher.custom_path.trim());
            if path.as_os_str().is_empty() {
                return Err(Failure::new(
                    "CUSTOM_LAUNCHER_NOT_SET",
                    "Custom Launcher Not Set",
                    "Choose a custom launcher executable in Roblox Launcher settings.",
                ));
            }
            if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe")) {
                return Err(Failure::new(
                    "CUSTOM_LAUNCHER_INVALID",
                    "Invalid Custom Launcher",
                    "The custom launcher must be an executable file.",
                )
                .detail(format!("Selected path: {}", path.display())));
            }
            if !path.exists() {
                return Err(Failure::new(
                    "LAUNCHER_NOT_FOUND",
                    "Custom Launcher Not Found",
                    "The selected custom launcher could not be found.",
                )
                .detail(format!("Expected path: {}", path.display())));
            }
            start(path, &[url])?;
            say!("[SUCCESS] Launched with Custom Launcher: {}", path.display());
        }
        kind @ ("bloxstrap" | "fishstrap" | "froststrap" | "voidstrap") => {
            let name = format!("{}{}", kind[..1].to_uppercase(), &kind[1..]);
            let path = paths::local_app_data().join(&name).join(format!("{name}.exe"));
            if !path.exists() {
                return Err(Failure::new(
                    "LAUNCHER_NOT_FOUND",
                    format!("{name} Not Found"),
                    format!("{name} is not installed. Install it or select another launcher."),
                )
                .detail(format!("Expected path: {}", path.display())));
            }
            start(&path, &["-player", url])?;
            say!("[SUCCESS] Launched with {name}!");
        }
        "client" => {
            quarantine_installers();
            let (version, path) = newest_client(&paths::local_app_data().join("Roblox").join("Versions"))?;
            start(&path, &[url])?;
            say!("[SUCCESS] Launched with Roblox Client from {version}!");
        }
        kind => {
            return Err(Failure::new(
                "LAUNCHER_INVALID",
                "Invalid Roblox Launcher",
                "The configured Roblox launcher is not supported.",
            )
            .detail(format!("Configured launcher: {kind}")));
        }
    }
    Ok(())
}

fn version_folders(versions: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(versions) else { return Vec::new() };
    entries
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .filter(|(name, path)| name.starts_with("version-") && path.is_dir())
        .collect()
}

/// When a program came to this computer. The folder around it does not tell that, its time changes with
/// every file that is moved.
fn arrival(program: &Path) -> Option<SystemTime> {
    let data = fs::metadata(program).ok()?;
    [data.modified(), data.created()].into_iter().flatten().max()
}

/// The versions of Roblox Studio are in the same place, they do not have the client.
fn newest_client(versions: &Path) -> Outcome<(String, PathBuf)> {
    let missing = |message: &str, detail: String| {
        Failure::new("ROBLOX_NOT_INSTALLED", "Roblox Client Not Found", message).detail(detail)
    };
    if !versions.exists() {
        return Err(missing(
            "Roblox Player does not appear to be installed.",
            format!("Expected directory: {}", versions.display()),
        ));
    }
    let folders = version_folders(versions);
    if folders.is_empty() {
        return Err(missing(
            "No installed Roblox Player version could be found.",
            format!("Versions directory: {}", versions.display()),
        ));
    }
    let clients = folders.into_iter().map(|(name, folder)| (name, folder.join(process::CLIENT)));
    clients.filter(|(_, client)| client.is_file()).max_by_key(|(_, client)| arrival(client)).ok_or_else(|| {
        Failure::new(
            "ROBLOX_EXECUTABLE_MISSING",
            "Roblox Client Not Found",
            "The Roblox Player executable is missing. Reinstall Roblox or select another launcher.",
        )
        .detail(format!("Expected path: {}", versions.join("version-*").join(process::CLIENT).display()))
    })
}

const INSTALLER: &str = "RobloxPlayerInstaller.exe";

fn quarantine_dir(local: &Path) -> PathBuf {
    local.join("RobloxAccountManager").join("Quarantine")
}

/// Moves the Roblox installers away, so they do not pop up when a client starts.
pub fn quarantine_installers() {
    quarantine_installers_in(&paths::local_app_data());
}

fn quarantine_installers_in(local: &Path) {
    for (name, folder) in version_folders(&local.join("Roblox").join("Versions")) {
        let installer = folder.join(INSTALLER);
        if !installer.exists() {
            continue;
        }
        let target = quarantine_dir(local).join(name.trim_start_matches("version-"));
        let moved = fs::create_dir_all(&target).and_then(|()| {
            let target = target.join(INSTALLER);
            if target.exists() { Ok(false) } else { fs::rename(&installer, &target).map(|()| true) }
        });
        match moved {
            Ok(true) => say!("[INFO] Moved installer from {name}"),
            Ok(false) => {}
            Err(error) => say!("[ERROR] Failed to move installer from {name}: {error}"),
        }
    }
}

/// Puts them back, Roblox needs them for its updates.
pub fn restore_installers() {
    restore_installers_in(&paths::local_app_data());
}

fn restore_installers_in(local: &Path) {
    let quarantine = quarantine_dir(local);
    let Ok(entries) = fs::read_dir(&quarantine) else { return };
    let mut is_done = true;
    for entry in entries.flatten() {
        let installer = entry.path().join(INSTALLER);
        let name = format!("version-{}", entry.file_name().to_string_lossy());
        let folder = local.join("Roblox").join("Versions").join(&name);
        // Nobody needs the installer of a version that was deleted meanwhile.
        if !installer.exists() || !folder.exists() {
            continue;
        }
        match fs::rename(&installer, folder.join(INSTALLER)) {
            Ok(()) => say!("[SUCCESS] Restored installer to {name}"),
            Err(error) => {
                say!("[ERROR] Failed to restore installer to {name}: {error}");
                is_done = false;
            }
        }
    }
    // What could not be put back stays for the next time.
    if is_done && fs::remove_dir_all(&quarantine).is_ok() {
        say!("[SUCCESS] Cleaned up quarantine folder");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply_with, set};

    fn target(place_id: &str, private_server: &str, job_id: &str) -> Destination {
        Destination {
            place_id: place_id.into(),
            private_server: private_server.into(),
            job_id: job_id.into(),
        }
    }

    fn launcher(kind: &str) -> Launcher {
        Launcher { kind: kind.into(), custom_path: String::new() }
    }

    #[test]
    fn links_match_the_original() {
        let head = "roblox-player:1+launchmode:play+gameinfo:TICKET+launchtime:5";
        let tail = "+browsertrackerid:9+robloxLocale:en_us+gameLocale:en_us";
        let place = "+placelauncherurl:https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=RequestGameJob\
                     &browserTrackerId=9&placeId=77&isPlayTogetherGame=false";
        let build = |target: &Destination, code| build_url("TICKET", 5, 9, target, code);
        assert_eq!(build(&target("", "", ""), None), format!("{head}{tail}"));
        assert_eq!(build(&target("77", "", ""), None), format!("{head}{place}{tail}"));
        assert_eq!(build(&target("77", "", "j-1"), None), format!("{head}{place}&gameId=j-1{tail}"));
        assert_eq!(build(&target("77", "", "j-1"), Some("c")), format!("{head}{place}&linkCode=c{tail}"));
    }

    #[test]
    fn wrong_input_is_refused_before_anything_starts() {
        set(|request| {
            if request.headers.iter().any(|(name, _)| *name == "X-CSRF-TOKEN") {
                reply_with(200, "rbx-authentication-ticket", "T")
            } else {
                reply_with(403, "x-csrf-token", "t")
            }
        });
        let code = |name: &str, target: &Destination| {
            launch(name, "c", target, &launcher("nothing")).unwrap_err().code
        };
        assert_eq!(code(" ", &target("1", "", "")), "ACCOUNT_MISSING");
        assert_eq!(code("A", &target("12a", "", "")), "PLACE_ID_INVALID");
        assert_eq!(code("A", &target("1", "", "a&b")), "JOB_ID_INVALID");
        assert_eq!(code("A", &target("1", "hello", "")), "PRIVATE_SERVER_INVALID");
        assert_eq!(code("A", &target("", "123", "")), "GAME_ID_MISSING");
        let own = "https://www.roblox.com/games/5?privateServerLinkCode=a_b-1";
        assert_eq!(code("A", &target("", own, "")), "LAUNCHER_INVALID");
        assert_eq!(code("A", &target("1", "", "")), "LAUNCHER_INVALID");
    }

    #[test]
    fn newest_version_is_used() {
        let folder = tempfile::tempdir().unwrap();
        let versions = folder.path().join("Versions");
        assert_eq!(newest_client(&versions).unwrap_err().code, "ROBLOX_NOT_INSTALLED");
        fs::create_dir_all(versions.join("version-old")).unwrap();
        assert_eq!(newest_client(&versions).unwrap_err().code, "ROBLOX_EXECUTABLE_MISSING");
        let install = |name: &str, program: &str, days: u64| {
            let folder = versions.join(name);
            fs::create_dir_all(&folder).unwrap();
            let time = SystemTime::now() + std::time::Duration::from_secs(days * 24 * 3600);
            fs::File::create(folder.join(program)).unwrap().set_modified(time).unwrap();
            fs::write(folder.join(INSTALLER), "").unwrap();
        };
        install("version-old", "RobloxPlayerBeta.exe", 1);
        assert_eq!(newest_client(&versions).unwrap().0, "version-old");
        install("version-new", "RobloxPlayerBeta.exe", 3);
        // Studio was updated last.
        install("version-studio", "RobloxStudioBeta.exe", 5);
        // Something changed in the folder of the old version.
        for _ in 0..2 {
            fs::remove_file(versions.join("version-old").join(INSTALLER)).unwrap();
            fs::write(versions.join("version-old").join(INSTALLER), "").unwrap();
            assert_eq!(newest_client(&versions).unwrap().0, "version-new");
        }
    }

    #[test]
    fn installers_are_moved_away_and_back() {
        let folder = tempfile::tempdir().unwrap();
        let version = folder.path().join("Roblox/Versions/version-1a");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join(INSTALLER), "x").unwrap();
        quarantine_installers_in(folder.path());
        assert!(!version.join(INSTALLER).exists());
        // Something is in the way, so it stays where it is.
        fs::create_dir_all(version.join(INSTALLER).join("blocked")).unwrap();
        restore_installers_in(folder.path());
        assert!(quarantine_dir(folder.path()).join("1a").join(INSTALLER).is_file());
        fs::remove_dir_all(version.join(INSTALLER)).unwrap();
        restore_installers_in(folder.path());
        assert!(version.join(INSTALLER).is_file());
        assert!(!quarantine_dir(folder.path()).exists());
    }
}
