//! Looks for newer versions on GitHub and installs them.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::core::{Failure, Outcome};
use crate::net::Request;
use crate::say;

/// Where new versions are published. A copy of this program that is developed further
/// needs its own place here, otherwise it would replace itself with this one.
const REPOSITORY: &str = "Q9550xRX570/Roblox-Account-Manager";
const LONGEST_NOTES: usize = 6000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: String,
}

/// The web page with the newest version.
pub fn releases_page() -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest")
}

fn numbers(version: &str) -> Vec<u64> {
    let version = version.trim_start_matches(['v', 'V']).to_lowercase();
    let end = [version.find("alpha"), version.find("beta")].into_iter().flatten().min();
    let version = &version[..end.unwrap_or(version.len())];
    let parts = version.trim_matches([' ', '.', '-']).split('.').map(|part| part.trim().parse());
    parts.collect::<Result<_, _>>().unwrap_or_else(|_| vec![0])
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    numbers(latest) > numbers(current)
}

fn find_release() -> Outcome<Option<Value>> {
    let failed = |message: &str| Failure::new("UPDATE_CHECK_FAILED", "Update Check Failed", message);
    let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let reply = Request::get(url).timeout(8).send().map_err(|error| {
        failed("GitHub could not be reached. Check your connection and try again.").detail(error).retryable()
    })?;
    if reply.status == 404 {
        // Nothing was published yet.
        return Ok(None);
    }
    if reply.status != 200 {
        let failure = failed("GitHub did not return the latest release.").detail(format!("HTTP {}", reply.status));
        let temporary = reply.status >= 500 || reply.status == 429;
        return Err(if temporary { failure.retryable() } else { failure });
    }
    let release = reply.json().unwrap_or_default();
    if version_of(&release).is_empty() {
        return Err(failed("GitHub returned a release without a version."));
    }
    Ok(Some(release))
}

fn text<'a>(object: &'a Value, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn version_of(release: &Value) -> String {
    text(release, "tag_name").trim_start_matches(['v', 'V']).trim().to_owned()
}

/// The newest version, nothing when there is none yet.
pub fn latest_release() -> Outcome<Option<Release>> {
    let release = find_release()?;
    Ok(release.map(|release| {
        let notes = text(&release, "body").trim().chars().take(LONGEST_NOTES).collect();
        Release { version: version_of(&release), notes }
    }))
}

struct Asset {
    url: String,
    name: String,
    size: Option<u64>,
    digest: String,
}

fn find_asset(release: &Value) -> Option<Asset> {
    let assets = release.get("assets").and_then(Value::as_array)?;
    let assets: Vec<Asset> = assets
        .iter()
        .map(|asset| Asset {
            url: text(asset, "browser_download_url").to_owned(),
            name: text(asset, "name").to_owned(),
            size: asset.get("size").and_then(Value::as_u64),
            digest: text(asset, "digest").to_owned(),
        })
        .filter(|asset| !asset.url.is_empty() && asset.name.to_lowercase().ends_with(".exe"))
        .collect();
    let version = version_of(release);
    let expected = format!("robloxaccountmanager-v{version}.exe");
    let is_numbered = |name: &str| {
        let version = name.strip_prefix("robloxaccountmanager-v").and_then(|rest| rest.strip_suffix(".exe"));
        version.is_some_and(|version| {
            let parts: Vec<&str> = version.split('.').collect();
            let is_number = |part: &&str| !part.is_empty() && part.bytes().all(|digit| digit.is_ascii_digit());
            (3..=4).contains(&parts.len()) && parts.iter().all(is_number)
        })
    };
    let rules: [&dyn Fn(&str) -> bool; 3] = [
        &|name| name == expected,
        &is_numbered,
        &|name| name == "robloxaccountmanager.exe",
    ];
    let index = rules.iter().find_map(|rule| assets.iter().position(|asset| rule(&asset.name.to_lowercase())))?;
    assets.into_iter().nth(index)
}

/// Checks a finished download against what the release says about it.
fn verify(path: &Path, asset: &Asset) -> Result<(), String> {
    let read = |error: io::Error| error.to_string();
    let mut file = File::open(path).map_err(read)?;
    let size = file.metadata().map_err(read)?.len();
    if size == 0 {
        return Err("The downloaded update file is empty.".into());
    }
    if let Some(expected) = asset.size.filter(|expected| *expected > 0 && *expected != size) {
        return Err(format!("The downloaded update is {size} bytes but the release lists {expected}."));
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    let mut start = [0; 2];
    if file.read_exact(&mut start).is_err() || start != *b"MZ" {
        return Err("The downloaded update is not a Windows executable.".into());
    }
    hash.update(start);
    loop {
        let count = file.read(&mut buffer).map_err(read)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let digest = asset.digest.to_lowercase();
    // GitHub calculates it for every file.
    let expected = digest.strip_prefix("sha256:").ok_or("The release has no checksum for the update.")?.trim();
    let actual: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if actual != expected {
        return Err("The downloaded update does not match the checksum published for the release.".into());
    }
    Ok(())
}

fn beside(program: &Path, ending: &str) -> PathBuf {
    let mut name = program.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

/// Where the version before stays until the new one runs. It can still be started, for the case that the computer turns
/// off before the new one is at its place.
fn before(program: &Path) -> PathBuf {
    program.with_extension("old.exe")
}

/// Puts the program back to its place when only the version before is left. Called by that one when it starts.
pub fn restore(running: &Path) {
    let name = running.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let Some(name) = name.strip_suffix(".old.exe") else { return };
    let program = running.with_file_name(format!("{name}.exe"));
    if program.exists() {
        return;
    }
    let copy = beside(&program, ".new");
    let restored = fs::copy(running, &copy).and_then(|_| fs::rename(&copy, &program));
    match restored {
        Ok(()) => say!("[INFO] An update was interrupted. The program is back at its place: {}", program.display()),
        Err(error) => say!("[WARNING] The program could not be put back after an interrupted update: {error}"),
    }
}

/// Downloads the newest version and puts it in the place of `program`, which can go on
/// until it is started again. `progress` gets the part that is done in percent.
pub fn update(program: &Path, progress: impl Fn(u8)) -> Result<(), String> {
    progress(0);
    let release = find_release().map_err(|failure| failure.message)?;
    let asset = release.as_ref().and_then(find_asset);
    let asset = asset.ok_or("No Roblox Account Manager executable was found in the latest release.")?;
    if !asset.url.starts_with(&format!("https://github.com/{REPOSITORY}/releases/download/")) {
        return Err("The update download address does not belong to the releases of this program.".into());
    }
    say!("[INFO] Downloading {} from {}", asset.name, asset.url);
    progress(2);
    let new = beside(program, ".new");
    let result = download(&asset, &new, &progress).and_then(|()| {
        verify(&new, &asset)?;
        replace(program, &new).map_err(|error| error.to_string())
    });
    if let Err(problem) = &result {
        let _ = fs::remove_file(&new);
        say!("[ERROR] The update could not be installed: {problem}");
        return result;
    }
    progress(100);
    say!("[SUCCESS] Update downloaded. It replaces: {}", program.display());
    Ok(())
}

fn download(asset: &Asset, path: &Path, progress: &impl Fn(u8)) -> Result<(), String> {
    let reply = Request::get(&asset.url).timeout(60).download().map_err(|error| error.to_string())?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("The server answered {}.", reply.status));
    }
    reply.save(path, |done| progress((2.0 + done * 95.0) as u8)).map_err(|error| error.to_string())
}

/// Windows does not let a running program be changed, but it can get another name.
fn replace(program: &Path, new: &Path) -> io::Result<()> {
    let old = before(program);
    if old.exists() {
        fs::remove_file(&old)?;
    }
    fs::rename(program, &old)?;
    fs::rename(new, program).inspect_err(|_| {
        let _ = fs::rename(&old, program);
    })
}

/// Deletes what an update leaves behind. The version before may need a moment to end.
pub fn clean_up(program: PathBuf) {
    // Versions before 2027 used `.old`.
    // Only once, a new download can begin while the others are still tried.
    let _ = fs::remove_file(beside(&program, ".new"));
    let leftovers = [before(&program), beside(&program, ".old")];
    if !leftovers.iter().any(|path| path.exists()) {
        return;
    }
    thread::spawn(move || {
        for _ in 0..20 {
            for path in &leftovers {
                let _ = fs::remove_file(path);
            }
            if !leftovers.iter().any(|path| path.exists()) {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;
    use crate::net::{Reply, testing};

    #[test]
    fn versions_are_compared_by_number() {
        for (current, latest, newer) in [
            ("2.7.5", "2.7.6", true),
            ("2.7.5", "v2.10.0", true),
            ("2.7.5", "2.7.5", false),
            ("2.7.5", "2.7.5.1", true),
            ("2.7.5", "2.7", false),
            ("2.7.5beta2", "2.7.5", false),
            ("2.7.5", "V2.7.6", true),
            ("2.7.5", "2.7.6-beta1", true),
            ("2.7.5", "nonsense", false),
        ] {
            assert_eq!(is_newer(current, latest), newer, "{current} -> {latest}");
        }
    }

    #[test]
    fn the_check_explains_problems() {
        testing::set(|request| {
            assert!(request.url.ends_with("/releases/latest"));
            testing::reply(200, r#"{"tag_name": "v2.8.0", "body": " Faster \n"}"#)
        });
        let release = Release { version: "2.8.0".into(), notes: "Faster".into() };
        assert_eq!(latest_release(), Ok(Some(release)));
        testing::set(|_| testing::reply(404, "{}"));
        assert_eq!(latest_release(), Ok(None));
        testing::set(|_| testing::reply(503, ""));
        let failure = latest_release().unwrap_err();
        assert!(failure.retryable && failure.detail == "HTTP 503");
        testing::set(|_| testing::reply(200, "{}"));
        assert_eq!(latest_release().unwrap_err().message, "GitHub returned a release without a version.");
    }

    #[test]
    fn the_file_for_the_version_is_chosen() {
        let release = |names: &[&str]| {
            let assets: Vec<Value> = names
                .iter()
                .map(|name| json!({"name": name, "browser_download_url": format!("https://github.com/{name}")}))
                .collect();
            json!({"tag_name": "v2.8.0", "assets": assets})
        };
        let chosen = |names: &[&str]| find_asset(&release(names)).map(|asset| asset.name);
        let names = ["notes.txt", "RobloxAccountManager.exe", "RobloxAccountManager-v2.7.9.exe", "robloxaccountmanager-v2.8.0.exe"];
        assert_eq!(chosen(&names).as_deref(), Some(names[3]));
        assert_eq!(chosen(&names[..3]).as_deref(), Some(names[2]));
        assert_eq!(chosen(&names[..2]).as_deref(), Some(names[1]));
        assert_eq!(chosen(&["Other.exe", "RobloxAccountManager-vnext.exe"]), None);
    }

    #[test]
    fn an_interrupted_update_is_undone() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("RAM.exe");
        fs::write(before(&program), "MZ old").unwrap();
        restore(&program);
        assert!(!program.exists(), "only the version before does this");
        restore(&before(&program));
        assert_eq!(fs::read(&program).unwrap(), b"MZ old");
        fs::write(&program, "MZ new").unwrap();
        restore(&before(&program));
        assert_eq!(fs::read(&program).unwrap(), b"MZ new");
    }

    #[test]
    fn a_verified_update_replaces_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("RAM.exe");
        fs::write(&program, "MZ old").unwrap();
        fs::write(before(&program), "MZ older").unwrap();
        let hash = |text: &str| Sha256::digest(text).iter().map(|byte| format!("{byte:02X}")).collect::<String>();
        let serve = |url: &'static str, digest: String, body: &'static str| {
            testing::set(move |request| {
                if request.url.starts_with("https://api.github.com/") {
                    let asset = json!({"name": "RobloxAccountManager.exe", "browser_download_url": url, "size": 6, "digest": digest});
                    return testing::reply(200, &json!({"tag_name": "9.0", "assets": [asset]}).to_string());
                }
                assert_eq!(request.url, url);
                testing::reply(200, "").map(|reply| Reply { body: body.into(), ..reply })
            });
        };
        let good = "https://github.com/Q9550xRX570/Roblox-Account-Manager/releases/download/v9.0/new.exe";
        for (url, digest, body, problem) in [
            ("https://example.com/new.exe", hash("MZ new"), "MZ new", "does not belong to the releases"),
            ("https://github.com/somebody/else/new.exe", hash("MZ new"), "MZ new", "does not belong to the releases"),
            (good, hash("MZ new"), "MZ longer", "the release lists 6"),
            (good, hash("MZ new"), "ZM new", "not a Windows executable"),
            (good, hash("MZ new"), "MZ bad", "does not match the checksum"),
        ] {
            serve(url, format!("sha256:{digest}"), body);
            let result = update(&program, |_| {}).unwrap_err();
            assert!(result.contains(problem), "{result}");
            assert_eq!(fs::read(&program).unwrap(), b"MZ old");
            assert!(!beside(&program, ".new").exists());
        }
        serve(good, String::new(), "MZ new");
        assert!(update(&program, |_| {}).unwrap_err().contains("no checksum"));
        serve(good, format!("sha256:{}", hash("MZ new")), "MZ new");
        let steps = RefCell::new(Vec::new());
        assert_eq!(update(&program, |step| steps.borrow_mut().push(step)), Ok(()));
        assert_eq!(*steps.borrow(), [0, 2, 97, 100]);
        assert_eq!(fs::read(&program).unwrap(), b"MZ new");
        assert_eq!(fs::read(before(&program)).unwrap(), b"MZ old");
        clean_up(program.clone());
        for _ in 0..100 {
            if !before(&program).exists() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("the old version is still there");
    }
}
