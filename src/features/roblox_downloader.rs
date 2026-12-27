//! Downloads Roblox for Windows from the servers of Roblox.

use std::fs;
use std::path::{Path, PathBuf};

use crate::core::{Settings, archive, paths};
use crate::net::{Reply, Request};
use crate::say;

const LATEST: &str = "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer/";
const FILES: &str = "https://setup-aws.rbxcdn.com";
const PROGRAM: &str = "RobloxPlayerBeta.exe";
const STUDIO: &str = "RobloxStudioBeta.exe";
/// The package with the program itself.
const MAIN_PACKAGE: &str = "RobloxApp.zip";

/// Where the contents of the packages belong.
const PACKAGES: [(&str, &str); 22] = [
    (MAIN_PACKAGE, ""),
    ("redist.zip", ""),
    ("shaders.zip", "shaders"),
    ("ssl.zip", "ssl"),
    ("WebView2.zip", ""),
    ("WebView2RuntimeInstaller.zip", "WebView2RuntimeInstaller"),
    ("content-avatar.zip", "content/avatar"),
    ("content-configs.zip", "content/configs"),
    ("content-fonts.zip", "content/fonts"),
    ("content-sky.zip", "content/sky"),
    ("content-sounds.zip", "content/sounds"),
    ("content-textures2.zip", "content/textures"),
    ("content-models.zip", "content/models"),
    ("content-platform-fonts.zip", "PlatformContent/pc/fonts"),
    (
        "content-platform-dictionaries.zip",
        "PlatformContent/pc/shared_compression_dictionaries",
    ),
    ("content-terrain.zip", "PlatformContent/pc/terrain"),
    ("content-textures3.zip", "PlatformContent/pc/textures"),
    ("extracontent-luapackages.zip", "ExtraContent/LuaPackages"),
    ("extracontent-translations.zip", "ExtraContent/translations"),
    ("extracontent-models.zip", "ExtraContent/models"),
    ("extracontent-textures.zip", "ExtraContent/textures"),
    ("extracontent-places.zip", "ExtraContent/places"),
];

const APP_SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
    <Settings>\n\
    \t<ContentFolder>content</ContentFolder>\n\
    \t<BaseUrl>http://www.roblox.com</BaseUrl>\n\
    </Settings>\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Downloaded(PathBuf),
    /// The version that is there.
    AlreadyThere(String),
}

/// Where Roblox itself installs its versions.
pub fn default_folder() -> PathBuf {
    paths::local_app_data().join("Roblox").join("Versions")
}

/// What to download and where to put it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// `None` for the latest one.
    pub version: Option<String>,
    pub folder: PathBuf,
    /// Whether other versions in the folder are removed.
    pub replace: bool,
}

impl Order {
    pub fn load(settings: &Settings) -> Result<Self, String> {
        let default = default_folder();
        if !settings.flag("roblox_downloader_customizations", false) {
            return Ok(Self {
                version: None,
                folder: default,
                replace: true,
            });
        }
        let version = settings
            .text("roblox_downloader_version")
            .trim()
            .to_lowercase();
        let version = (!version.is_empty() && version != "live")
            .then(|| full_name(&version))
            .transpose()?;
        let folder = settings.text("roblox_downloader_location");
        let folder = if folder.trim().is_empty() {
            default.clone()
        } else {
            paths::expand(folder.trim())
        };
        let replace = paths::absolute(&folder) == paths::absolute(&default);
        Ok(Self {
            version,
            folder,
            replace,
        })
    }
}

/// The name of a version as it is used by the servers.
fn full_name(version: &str) -> Result<String, String> {
    let version = version.trim().to_lowercase();
    let hash = version.strip_prefix("version-").unwrap_or(&version);
    if hash.is_empty() || !hash.bytes().all(|letter| letter.is_ascii_alphanumeric()) {
        return Err("The Roblox version hash contains invalid characters.".into());
    }
    Ok(format!("version-{hash}"))
}

fn ask(url: &str) -> Result<Reply, String> {
    Request::get(url)
        .timeout(30)
        .send()
        .map_err(|error| error.to_string())
}

fn latest_version() -> Result<String, String> {
    let reply = ask(LATEST)?;
    if !reply.ok() {
        return Err(format!(
            "Roblox did not return its latest version (HTTP {}).",
            reply.status
        ));
    }
    let answer = reply.json().map_err(|error| error.to_string())?;
    match answer["clientVersionUpload"].as_str() {
        Some(version) if !version.is_empty() => full_name(version),
        _ => Err("Roblox ClientSettings did not return clientVersionUpload.".into()),
    }
}

/// The start of the addresses of all packages, and the packages with their folders.
fn find_packages(version: &str) -> Result<(String, Vec<(&'static str, &'static str)>), String> {
    let mut address = format!("{FILES}/{version}-");
    let mut reply = ask(&format!("{address}rbxPkgManifest.txt"))?;
    if !reply.ok() {
        address = format!("{FILES}/channel/common/{version}-");
        reply = ask(&format!("{address}rbxPkgManifest.txt"))?;
    }
    if !reply.ok() {
        return Err(format!(
            "Failed to fetch the Roblox package manifest (HTTP {}).",
            reply.status
        ));
    }
    let text = reply.text();
    let mut lines = text.lines().map(str::trim);
    if lines.next() != Some("v0") {
        return Err("Roblox returned an unsupported package manifest.".into());
    }
    let mut packages = Vec::new();
    for name in lines.filter(|line| line.ends_with(".zip")) {
        let package = PACKAGES.into_iter().find(|(known, _)| *known == name);
        packages.push(
            package
                .ok_or_else(|| format!("The manifest contains an unsupported package: {name}"))?,
        );
    }
    // The program comes last: without it an unfinished download is recognized.
    let main = packages.iter().position(|(name, _)| *name == MAIN_PACKAGE);
    let main = packages.remove(main.ok_or("The selected version is not WindowsPlayer.")?);
    packages.push(main);
    Ok((address, packages))
}

/// Removes a folder, but nothing that a link leads to.
fn remove_folder(folder: &Path) -> Result<(), String> {
    match fs::symlink_metadata(folder) {
        Ok(entry) if entry.is_symlink() => Err(format!(
            "Refused to remove unsafe version path: {}",
            folder.display()
        )),
        Ok(_) => fs::remove_dir_all(folder).map_err(|error| error.to_string()),
        Err(_) => Ok(()),
    }
}

/// Removes the other versions of the player. Roblox Studio stays.
fn remove_others(folder: &Path, version: &str) -> Result<(), String> {
    let mut failures = Vec::new();
    for entry in fs::read_dir(folder)
        .map_err(|error| error.to_string())?
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let other =
            name.to_lowercase().starts_with("version-") && !name.eq_ignore_ascii_case(version);
        if !other || !entry.path().is_dir() || entry.path().join(STUDIO).exists() {
            continue;
        }
        match remove_folder(&entry.path()) {
            Ok(()) => say!("[Roblox Downloader] Removed old version: {name}"),
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Failed to remove old Roblox versions. Close Roblox and try again.\n{}",
        failures.join("\n")
    ))
}

/// `progress` gets the finished part in percent and what is done right now.
pub fn download(order: Order, progress: impl Fn(u8, &str)) -> Result<Done, String> {
    let result = download_version(order, &progress);
    if let Err(error) = &result {
        say!("[Roblox Downloader] Download failed: {error}");
    }
    result
}

fn download_version(order: Order, progress: &impl Fn(u8, &str)) -> Result<Done, String> {
    let write = |error: std::io::Error| error.to_string();
    progress(0, "Fetching latest version");
    let version = order.version.map_or_else(latest_version, Ok)?;
    fs::create_dir_all(&order.folder).map_err(write)?;
    if order.replace {
        remove_others(&order.folder, &version)?;
    }
    let target = order.folder.join(&version);
    if target.join(PROGRAM).exists() {
        progress(100, "Already downloaded");
        return Ok(Done::AlreadyThere(version));
    }
    remove_folder(&target)?;

    progress(1, "Fetching package manifest");
    let (address, packages) = find_packages(&version)?;
    say!(
        "[Roblox Downloader] Downloading {version} with {} packages.",
        packages.len()
    );
    fs::create_dir_all(&target).map_err(write)?;
    let installed = (|| {
        fs::write(target.join("AppSettings.xml"), APP_SETTINGS).map_err(write)?;
        install(&address, &packages, &target, progress)?;
        if target.join(PROGRAM).exists() {
            return Ok(());
        }
        Err(format!(
            "Installation is incomplete. {PROGRAM} was not found."
        ))
    })();
    if installed.is_err() {
        let _ = fs::remove_dir_all(&target);
    }
    installed?;
    progress(100, "Download complete");
    say!(
        "[Roblox Downloader] Installed {version} to {}",
        target.display()
    );
    Ok(Done::Downloaded(target))
}

fn install(
    address: &str,
    packages: &[(&str, &str)],
    target: &Path,
    progress: &impl Fn(u8, &str),
) -> Result<(), String> {
    let part = 96.0 / packages.len() as f64;
    let file = target.join("package.tmp");
    for (index, (name, folder)) in packages.iter().enumerate() {
        let start = 2.0 + index as f64 * part;
        let task = format!("Downloading {name}");
        progress(start as u8, &task);
        let reply = Request::get(format!("{address}{name}"))
            .timeout(120)
            .download();
        let reply = reply.map_err(|error| error.to_string())?;
        if reply.status != 200 {
            return Err(format!(
                "{name} could not be downloaded (HTTP {}).",
                reply.status
            ));
        }
        let report = |done: f64| progress((start + part * 0.8 * done) as u8, &task);
        reply
            .save(&file, report)
            .map_err(|error| error.to_string())?;
        let task = format!("Extracting {name}");
        let report = |done: f64| progress((start + part * (0.8 + 0.2 * done)) as u8, &task);
        archive::extract(&file, &target.join(folder), report)
            .map_err(|error| format!("{name}: {error}"))?;
        fs::remove_file(&file).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::net::testing;

    /// Answers like the servers of Roblox do. Every package has one file.
    fn servers(manifest: &'static str) {
        testing::set(move |request| {
            let url = request.url.as_str();
            if url == LATEST {
                return testing::reply(200, r#"{"clientVersionUpload":"version-0123ABCD"}"#);
            }
            let Some(name) = url.strip_prefix(&format!("{FILES}/channel/common/version-0123abcd-"))
            else {
                return testing::reply(403, "");
            };
            match name {
                "rbxPkgManifest.txt" => testing::reply(200, manifest),
                MAIN_PACKAGE => Ok(Reply {
                    status: 200,
                    body: archive::pack(&[(PROGRAM, "MZ")]),
                    ..Reply::default()
                }),
                "content-fonts.zip" => {
                    let body = archive::pack(&[("families\\Arial.json", "{}")]);
                    Ok(Reply {
                        status: 200,
                        body,
                        ..Reply::default()
                    })
                }
                _ => testing::reply(404, ""),
            }
        });
    }

    fn order(folder: &Path, version: &str, replace: bool) -> Order {
        let version = (!version.is_empty()).then(|| version.to_owned());
        Order {
            version,
            folder: folder.to_owned(),
            replace,
        }
    }

    const MANIFEST: &str =
        "v0\r\nRobloxApp.zip\r\nabc\r\n1\r\n2\r\ncontent-fonts.zip\r\ndef\r\n3\r\n4\r\n";

    #[test]
    fn a_version_is_installed_once() {
        let folder = tempfile::tempdir().unwrap();
        let versions = folder.path().join("Versions");
        for (old, file) in [
            ("version-old", PROGRAM),
            ("version-studio", STUDIO),
            ("Other", PROGRAM),
        ] {
            fs::create_dir_all(versions.join(old)).unwrap();
            fs::write(versions.join(old).join(file), "").unwrap();
        }
        servers(MANIFEST);
        let steps = RefCell::new(Vec::new());
        let done = download(order(&versions, "", true), |percent, task| {
            steps.borrow_mut().push((percent, task.to_owned()))
        });
        let target = versions.join("version-0123abcd");
        assert_eq!(done, Ok(Done::Downloaded(target.clone())));
        assert_eq!(
            fs::read_to_string(target.join("content/fonts/families/Arial.json")).unwrap(),
            "{}"
        );
        assert!(target.join(PROGRAM).exists() && target.join("AppSettings.xml").exists());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 3);
        assert!(!versions.join("version-old").exists());
        assert!(versions.join("version-studio").exists() && versions.join("Other").exists());
        let steps = steps.into_inner();
        assert!(steps.is_sorted_by_key(|(percent, _)| *percent));
        let find = |task: &str| steps.iter().find(|(_, name)| name == task).unwrap().0;
        assert_eq!(find("Downloading content-fonts.zip"), 2);
        assert_eq!(find("Downloading RobloxApp.zip"), 50);
        assert_eq!(steps.last().unwrap(), &(100, "Download complete".into()));

        let again = download(order(&versions, "version-0123abcd", false), |_, _| {});
        assert_eq!(again, Ok(Done::AlreadyThere("version-0123abcd".into())));
    }

    #[test]
    fn failed_downloads_leave_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let fail = |manifest| {
            servers(manifest);
            download(order(folder.path(), "", false), |_, _| {}).unwrap_err()
        };
        assert_eq!(
            fail("v0\nRobloxApp.zip\nssl.zip\n"),
            "ssl.zip could not be downloaded (HTTP 404)."
        );
        assert_eq!(
            fail("v0\nssl.zip\n"),
            "The selected version is not WindowsPlayer."
        );
        assert_eq!(
            fail("v0\n../x.zip\n"),
            "The manifest contains an unsupported package: ../x.zip"
        );
        assert_eq!(
            fail("v1\n"),
            "Roblox returned an unsupported package manifest."
        );
        testing::set(|_| testing::reply(500, ""));
        let error = download(order(folder.path(), "version-1", false), |_, _| {}).unwrap_err();
        assert_eq!(
            error,
            "Failed to fetch the Roblox package manifest (HTTP 500)."
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_settings_choose_version_and_folder() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::new(folder.path());
        settings
            .save("roblox_downloader_version", "ABC123")
            .unwrap();
        settings
            .save("roblox_downloader_location", "/games")
            .unwrap();
        assert_eq!(
            Order::load(&settings),
            Ok(order(&default_folder(), "", true))
        );
        settings
            .save("roblox_downloader_customizations", true)
            .unwrap();
        assert_eq!(
            Order::load(&settings),
            Ok(order(Path::new("/games"), "version-abc123", false))
        );
        settings
            .save("roblox_downloader_version", " Live ")
            .unwrap();
        settings.save("roblox_downloader_location", "").unwrap();
        assert_eq!(
            Order::load(&settings),
            Ok(order(&default_folder(), "", true))
        );
        settings.save("roblox_downloader_version", "../x").unwrap();
        assert!(Order::load(&settings).is_err());
    }
}
