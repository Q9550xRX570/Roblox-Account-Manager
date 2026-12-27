//! The portable Chromium that can be used to sign in.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::core::{Failure, Outcome, archive};
use crate::net::{NetError, Reply, Request};

const SNAPSHOTS: &str = "https://storage.googleapis.com/chromium-browser-snapshots/Win_x64";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub installed: bool,
    /// Empty when it is not known.
    pub build: String,
    pub latest: String,
}

impl Status {
    /// Explains the status for the button.
    pub fn describe(&self) -> String {
        let Self { installed, build, latest } = self;
        if !installed {
            return format!("Latest snapshot: {latest}\nDownload portable Chromium.");
        }
        let shown = if build.is_empty() { "Unknown" } else { build };
        let advice = if !build.is_empty() && build != latest {
            "Reinstall Chromium to update it."
        } else {
            "You can reinstall Chromium with a clean copy."
        };
        format!("Installed snapshot: {shown}\nLatest snapshot: {latest}\n{advice}")
    }
}

fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("Chromium")
}

fn folder(data_dir: &Path) -> PathBuf {
    root(data_dir).join("chrome-win64")
}

pub fn program(data_dir: &Path) -> PathBuf {
    folder(data_dir).join("chrome.exe")
}

fn is_program(path: &Path) -> bool {
    let mut start = [0; 2];
    let is_large = fs::metadata(path).is_ok_and(|data| data.len() >= 4096);
    is_large && fs::File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == *b"MZ"
}

/// Returns the program when it can be used.
pub fn check(data_dir: &Path) -> Outcome<PathBuf> {
    let program = program(data_dir);
    if !program.is_file() {
        let text = "Download Chromium from Settings before using it for browser login.";
        return Err(Failure::new("CHROMIUM_NOT_INSTALLED", "Chromium Is Not Installed", text)
            .detail(format!("Missing executable: {}", program.display())));
    }
    if !is_program(&program) {
        let text = "The Chromium executable is incomplete or corrupted. Reinstall Chromium.";
        return Err(Failure::new("CHROMIUM_INVALID", "Chromium Installation Invalid", text)
            .detail(format!("Invalid executable: {}", program.display())));
    }
    Ok(program)
}

fn build(data_dir: &Path) -> String {
    let text = fs::read_to_string(folder(data_dir).join("snapshot_build.txt")).unwrap_or_default();
    let build = text.trim();
    if build.bytes().all(|letter| letter.is_ascii_digit()) { build.to_owned() } else { String::new() }
}

/// Another answer than success is a failure too.
fn good(reply: Reply) -> Result<Reply, String> {
    if reply.ok() { Ok(reply) } else { Err(format!("HTTP {}", reply.status)) }
}

fn latest_build() -> Result<String, (bool, String)> {
    let reply = Request::get(format!("{SNAPSHOTS}/LAST_CHANGE")).timeout(30).send().map_err(net_error)?;
    let build = good(reply).map_err(|error| (false, error))?.text().trim().to_owned();
    if build.is_empty() || !build.bytes().all(|letter| letter.is_ascii_digit()) {
        return Err((false, format!("Unexpected Chromium build value: {build}")));
    }
    Ok(build)
}

/// Whether the time was up, and the text.
fn net_error(error: NetError) -> (bool, String) {
    (matches!(error, NetError::Timeout(_)), error.to_string())
}

pub fn status(data_dir: &Path) -> Outcome<Status> {
    let latest = latest_build().map_err(|(timeout, detail)| {
        let text = "The latest Chromium version could not be checked.";
        let failure = if timeout {
            Failure::new("CHROMIUM_STATUS_TIMEOUT", "Chromium Check Timed Out", text)
        } else {
            Failure::new("CHROMIUM_STATUS_FAILED", "Chromium Check Failed", text)
        };
        failure.detail(detail).retryable()
    })?;
    Ok(Status { installed: check(data_dir).is_ok(), build: build(data_dir), latest })
}

/// Downloads the newest version. The old one stays until the new one is complete.
pub fn install(data_dir: &Path, progress: impl Fn(u8, &str)) -> Outcome {
    let root = root(data_dir);
    let staging = root.join(format!("chromium-install-{}", crate::core::uuid::new()));
    let result = install_in(data_dir, &staging, &progress);
    let _ = fs::remove_dir_all(&staging);
    result.map_err(|(timeout, detail)| {
        let failure = if timeout {
            let text = "The Chromium download timed out. Check your connection and try again.";
            Failure::new("CHROMIUM_DOWNLOAD_TIMEOUT", "Chromium Download Timed Out", text)
        } else {
            let text = "Chromium could not be downloaded. Check your connection and try again.";
            Failure::new("CHROMIUM_DOWNLOAD_FAILED", "Chromium Download Failed", text)
        };
        failure.detail(detail).retryable()
    })
}

fn install_in(data_dir: &Path, staging: &Path, progress: &impl Fn(u8, &str)) -> Result<(), (bool, String)> {
    let local = |error: std::io::Error| (false, error.to_string());
    fs::create_dir_all(staging).map_err(local)?;
    progress(0, "Fetching version...");
    let build = latest_build()?;
    let package = staging.join("chromium.zip");
    let url = format!("{SNAPSHOTS}/{build}/chrome-win.zip");
    let download = Request::get(url).timeout(300).download().map_err(net_error)?;
    if download.status != 200 {
        return Err((false, format!("HTTP {}", download.status)));
    }
    download.save(&package, |part| progress(1 + (part * 77.0) as u8, "Downloading...")).map_err(local)?;
    archive::extract(&package, staging, |part| progress(80 + (part * 18.0) as u8, "Extracting...")).map_err(local)?;
    let new = staging.join("chrome-win");
    if !is_program(&new.join("chrome.exe")) {
        return Err((false, "chrome.exe is missing from the downloaded archive.".into()));
    }
    fs::write(new.join("snapshot_build.txt"), &build).map_err(local)?;

    let target = folder(data_dir);
    let backup = target.with_file_name("chrome-win64.backup");
    let had_one = target.exists();
    if had_one {
        if backup.exists() {
            fs::remove_dir_all(&backup).map_err(local)?;
        }
        fs::rename(&target, &backup).map_err(local)?;
    }
    if let Err(error) = fs::rename(&new, &target) {
        if had_one {
            let _ = fs::rename(&backup, &target);
        }
        return Err(local(error));
    }
    let _ = fs::remove_dir_all(&backup);
    progress(100, "");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing;

    fn servers(build: &'static str, program: String) {
        testing::set(move |request| {
            if request.url.ends_with("LAST_CHANGE") {
                return testing::reply(200, build);
            }
            assert_eq!(request.url, format!("{SNAPSHOTS}/{build}/chrome-win.zip"));
            let archive = archive::pack(&[("chrome-win/chrome.exe", &program)]);
            testing::reply(200, "").map(|reply| Reply { body: archive, ..reply })
        });
    }

    #[test]
    fn a_new_version_replaces_the_old_one_only_when_it_works() {
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path();
        assert_eq!(check(data).unwrap_err().code, "CHROMIUM_NOT_INSTALLED");
        servers("100", format!("MZ{}", "x".repeat(5000)));
        install(data, |_, _| {}).unwrap();
        assert_eq!(status(data).unwrap(), Status { installed: true, build: "100".into(), latest: "100".into() });

        servers("200", "broken".into());
        assert_eq!(install(data, |_, _| {}).unwrap_err().code, "CHROMIUM_DOWNLOAD_FAILED");
        let now = status(data).unwrap();
        assert_eq!((now.installed, now.build.as_str(), now.latest.as_str()), (true, "100", "200"));
        assert!(now.describe().ends_with("Reinstall Chromium to update it."));
        assert_eq!(fs::read_dir(root(data)).unwrap().count(), 1);
    }
}
