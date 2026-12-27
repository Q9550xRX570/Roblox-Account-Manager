# Notes for agents and new sessions

## Goal

This is the user's own application, not just a port. It started as a Rust port of a
Python program (GPL-3.0, credited in the README), and on top of that the user wants to build their own product with
their own features. The port is the finished first step.

- The user wants two interfaces, chosen in Settings > General: Classic (the look of the original, do not change it
  without being asked) and Modern (round panels, account cards, a bar that starts them; the layout follows the music
  player Mochy, without its code, name or pictures). New features should fit into both.
- The original is a starting point, not a limit. Matching it further is not a goal by itself.
- "Roblox Account Manager", the icon and version 0.1.0 are temporary. Still open, ask the user: final name and icon,
  a Discord link (`DISCORD` in `src/ui/pages/accounts/mod.rs`, not shown in Modern yet) and which features come first.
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
- Modern: menu, bar and all pages are done. Dialogs, the password window and Setup still have the classic arrangement,
  only with round corners.
- No release is published. The updater looks at the releases of this repository, asset `RobloxAccountManager-v<version>.exe`.

## Working

- `cargo test --lib` (also on Linux). Windows check from Linux, needs mingw-w64:
  `cargo check --all-targets --target x86_64-pc-windows-gnu`. `.github/workflows/build.yml` builds the exe.
- Do not run plain `cargo fmt`, it changes files that are formatted by hand. Only edited files:
  `rustfmt --edition 2024 --config-path rustfmt.toml --config skip_children=true <files>`
- Wine can try the Windows build. Start it with `env -i HOME=/root PATH=$PATH ...`, a variable of the cloud session
  makes its server crash otherwise.
- Look at pages without a window: `cargo run --example screens -- <out> <data folder> [scale] [part]...`
- Commit and push after every small step. Look at `git status` first, tests with Wine can leave files here.

## Structure

- `src/ui/host.rs` opens windows (winit, softbuffer) and `raster.rs` paints egui on the CPU. There is no eframe.
- `src/ui/program.rs` goes from the password window to `App` (`app.rs`). Pages use `Core`; background work goes through
  `core.tasks.run(name, work, done)`, changes to the whole program through `core.act(|app| ...)`.
- `Style::modern` tells which interface is shown. `framed` and buttons get round corners from it, so most of the program
  only needs one code path. Own code of Modern: `src/ui/main_window/modern.rs`, `src/ui/pages/accounts/modern.rs` and
  the parts several pages share, `src/ui/pages/modern.rs`.
- `src/ui/pages/form.rs` places settings: below each other in Classic, every section as a card in Modern. New settings
  use it and need no code for the interfaces.
- All unsafe code is in `src/platform/windows`, with stand-ins in `src/platform/other`.
- Style: a `//!` sentence for every module, short plain comments, no abbreviations, lines up to 120 characters.

## Decisions that differ from the original on purpose

- The user removed the Account Creator, the Roblox downloader and the WebSocket server. A different way for other
  programs to control this one may come later. The Headless Manager stays.
- "Wipe All Data" deletes only known files of the program.
- A problem that can pass, above all right after Windows has started, never turns a setting off. Multi Roblox waits for
  Roblox to close, the tray icon and the grid keys are tried again for a minute.
- One copy of the program for each data folder (`src/features/instance.rs`), a second one shows the first and ends.
- A file that is there but cannot be read is never overwritten (`src/core/atomic.rs`).
- Passwords and cookies are copied with `core.copy_secret`, which keeps them out of the clipboard history.
- No Selenium or ChromeDriver. The format of saved and encrypted files stays the one of the original. The data folder is
  `%LOCALAPPDATA%\RobloxAccountManager`, the folder of the original is not touched.
