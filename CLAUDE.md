# Notes for agents and new sessions

## Goal

This is the user's own application, not just a port. It started as a Rust port of a
Python program (GPL-3.0, credited in the README), and on top of that the user wants to build their own product with
their own features. The port is the finished first step.

- Keep the look of the interface. New features should fit into it.
- The original is a starting point, not a limit. Matching it further is not a goal by itself.
- "Roblox Account Manager", the icon and version 0.1.0 are temporary. Still open, ask the user: final name and icon,
  a Discord link (`DISCORD` in `src/ui/pages/accounts.rs`) and which features come first.
- Nothing of the original author is shown in the program: no name, links, icon or donations. Do not bring them back.
- The license stays GPL-3.0 and the one credit line in the README stays, the license needs it.

The user writes in Turkish; answer in Turkish.

## State

The features of the original are ported, except the removed ones below. Open:

- Nothing was tried against real Roblox servers or with a real account.
- Browser sign-in (`src/features/browser`) was only tested with headless Chromium: Chrome and Edge use the same
  protocol, Firefox uses WebDriver BiDi and is untested.
- Video backgrounds (`src/platform/windows/video.rs`) and showing the window again from the tray are untested on real
  Windows. Wine can not play the test video; the test in that file runs in GitHub Actions.
- Pictures not compared with the original yet: password window, games list and favorites.
- No release is published. The updater looks at the releases of this repository, asset `RobloxAccountManager-v<version>.exe`.

## Working

- `cargo test --lib` (also on Linux). Windows check from Linux, needs mingw-w64:
  `cargo check --all-targets --target x86_64-pc-windows-gnu`. `.github/workflows/build.yml` builds the exe.
- Do not run plain `cargo fmt`, it changes files that are formatted by hand. Only edited files:
  `rustfmt --edition 2024 --config-path rustfmt.toml --config skip_children=true <files>`
- Look at pages without a window: `cargo run --example screens -- <out> <data folder> [scale] [part]...`
- Commit and push after every small step. Look at `git status` first, tests with Wine can leave files here.

## Structure

- `src/ui/host.rs` opens windows (winit, softbuffer) and `raster.rs` paints egui on the CPU. There is no eframe.
- `src/ui/program.rs` goes from the password window to `App` (`app.rs`). Pages use `Core`; background work goes through
  `core.tasks.run(name, work, done)`, changes to the whole program through `core.act(|app| ...)`.
- All unsafe code is in `src/platform/windows`, with stand-ins in `src/platform/other`.
- Style: a `//!` sentence for every module, short plain comments, no abbreviations, lines up to 120 characters.

## Decisions that differ from the original on purpose

- The user removed the Account Creator, the Roblox downloader and the WebSocket server. A different way for other
  programs to control this one may come later. The Headless Manager stays.
- "Wipe All Data" deletes only known files of the program.
- No Selenium or ChromeDriver. The format of saved and encrypted files stays the one of the original. The data folder is
  `%LOCALAPPDATA%\RobloxAccountManager`, the folder of the original is not touched.
