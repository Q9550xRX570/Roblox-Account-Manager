//! Build script embedding Windows PE version metadata and application icon via `winres`.
//!
//! Populating `FileDescription`, `ProductName`, `CompanyName`, `FileVersion`, and an icon
//! significantly reduces antivirus heuristic false positives on unsigned Windows binaries.

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_owned());

    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/icon.ico")
        .set("ProductName", "Roblox Account Manager")
        .set(
            "FileDescription",
            "Clean-room, security-first Roblox Account Manager",
        )
        .set("CompanyName", "Roblox Account Manager Contributors")
        .set("InternalName", "ram-app")
        .set("OriginalFilename", "ram-app.exe")
        .set("LegalCopyright", "GPL-3.0-or-later")
        .set("FileVersion", &version)
        .set("ProductVersion", &version);

    if let Err(err) = res.compile() {
        // On native Windows builds (local PC and GitHub Actions windows-latest), PE metadata
        // is mandatory so release binaries are never emitted without version info or icon.
        if cfg!(windows) {
            panic!("Failed to compile Windows resources with winres: {err}");
        }
        // When cross-checking from Linux via cargo-xwin without a windres/rc.exe host binary,
        // emit a warning instead of failing type-checking.
        println!("cargo:warning=Skipping Windows resource compilation on non-Windows host: {err}");
    }
}
