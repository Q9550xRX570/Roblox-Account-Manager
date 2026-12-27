# Notes for agents and new sessions

## Goal

This is the user's own application, not just a port. It started from evanovar/RobloxAccountManager 2.7.5
(Python/PySide6, GPL-3.0): the same interface on a faster native Rust base, and on top of that the user wants to build
their own product with their own features. The port is the finished first step.

- Keep the look of the interface. New features should fit into it.
- The original is a starting point, not a limit. Matching it further is not a goal by itself.
- Still open, ask the user: name, icon, version number, links (Discord, donations) and which features come first.
  The program still shows the name and links of Evanovar.
- The license stays GPL-3.0 and the credit to evanovar stays, also under a new name.

The user writes in Turkish; answer in Turkish.

## State

Every page and feature of the original is ported. Open:

- Nothing was tried against real Roblox servers or with a real account.
- Browser sign-in (`src/features/browser`) was only tested with headless Chromium: Chrome and Edge use the same
  protocol, Firefox uses WebDriver BiDi and is untested.
- Video backgrounds (`src/platform/windows/video.rs`) and showing the window again from the tray are untested on real
  Windows. Wine can not play the test video; the test in that file runs in GitHub Actions.
- Pictures not compared with the original yet: password window, Account Creator, games list and favorites.
- No release is published. The updater looks at the releases of this repository, asset `EvanovarRAM-v<version>.exe`.

## Working

- `cargo test --lib` (also on Linux). Windows check from Linux, needs mingw-w64:
  `cargo check --all-targets --target x86_64-pc-windows-gnu`. `.github/workflows/build.yml` builds the exe.
- Do not run plain `cargo fmt`, it changes files that are formatted by hand. Only edited files:
  `rustfmt --edition 2024 --config-path rustfmt.toml --config skip_children=true <files>`
- Look at pages without a window: `cargo run --example screens -- <out> <data folder> [scale] [part]...`
- Original for comparison: `git clone https://github.com/evanovar/RobloxAccountManager` outside of this folder.
- Commit and push after every small step. Look at `git status` first, tests with Wine can leave files here.

## Structure

- `src/ui/host.rs` opens windows (winit, softbuffer) and `raster.rs` paints egui on the CPU. There is no eframe.
- `src/ui/program.rs` goes from the password window to `App` (`app.rs`). Pages use `Core`; background work goes through
  `core.tasks.run(name, work, done)`, changes to the whole program through `core.act(|app| ...)`.
- All unsafe code is in `src/platform/windows`, with stand-ins in `src/platform/other`.
- Style: a `//!` sentence for every module, short plain comments, no abbreviations, lines up to 120 characters.

## Decisions that differ from the original on purpose

- The Account Creator only suggests names and passwords. People sign up themselves: no invented birthdays, no hiding
  of automation.
- "Wipe All Data" deletes only known files of the program.
- No Selenium or ChromeDriver. Existing data folders and encrypted files have to stay readable in both directions.
