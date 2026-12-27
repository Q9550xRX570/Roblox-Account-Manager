//! Finds the browser that was chosen in the settings.

use std::env;
use std::path::{Path, PathBuf};

use crate::core::{Failure, Outcome, Settings};
use crate::features::chromium;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    pub label: &'static str,
    pub program: PathBuf,
    /// Firefox speaks another language than the others.
    pub is_firefox: bool,
}

/// Name, label, variables with parent folders, path in there and names on other systems.
type Known = (&'static str, &'static str, &'static [&'static str], &'static [&'static str], [&'static str; 2]);
const KNOWN: [Known; 3] = [
    (
        "chrome",
        "Google Chrome",
        &["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"],
        &["Google", "Chrome", "Application", "chrome.exe"],
        ["chrome.exe", "google-chrome"],
    ),
    (
        "firefox",
        "Mozilla Firefox",
        &["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"],
        &["Mozilla Firefox", "firefox.exe"],
        ["firefox.exe", "firefox"],
    ),
    (
        "edge",
        "Microsoft Edge",
        &["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"],
        &["Microsoft", "Edge", "Application", "msedge.exe"],
        ["msedge.exe", "microsoft-edge"],
    ),
];

pub fn find(settings: &Settings, data_dir: &Path) -> Outcome<Browser> {
    let chosen = settings.text("browser_type").trim().to_lowercase();
    if chosen == "chromium" {
        let program = chromium::check(data_dir)?;
        return Ok(Browser { label: "Chromium", program, is_firefox: false });
    }
    let chosen = if chosen.is_empty() { "chrome" } else { &chosen };
    let Some((key, label, parents, path, names)) = KNOWN.into_iter().find(|(key, ..)| *key == chosen) else {
        let text = "Select Chrome, Firefox, Edge, or Chromium in Browser Engine settings.";
        return Err(Failure::new("BROWSER_SELECTION_INVALID", "Invalid Browser Selection", text)
            .detail(format!("Configured browser: {chosen}")));
    };
    let parents = parents.iter().filter_map(env::var_os).filter(|parent| !parent.is_empty());
    let standard = parents.map(|parent| path.iter().fold(PathBuf::from(parent), |all, part| all.join(part)));
    let search = env::var_os("PATH").unwrap_or_default();
    let others = env::split_paths(&search).flat_map(|folder| names.map(|name| folder.join(name)));
    let standard: Vec<PathBuf> = standard.collect();
    if let Some(program) = standard.iter().cloned().chain(others).find(|program| program.is_file()) {
        return Ok(Browser { label, program, is_firefox: key == "firefox" });
    }
    let text = format!(
        "{label} could not be found. Select another browser or use the built-in Chromium under Settings -> Misc."
    );
    let checked: Vec<String> = standard.iter().map(|path| path.display().to_string()).collect();
    let code = format!("{}_NOT_INSTALLED", key.to_uppercase());
    Err(Failure::new(&code, &format!("{label} Not Found"), text)
        .detail(format!("Checked paths:\n{}", checked.join("\n"))))
}
