# Notes for agents and new sessions

A native Windows program that manages several Roblox accounts, written in Rust. This file has what every session
needs. Read the others when the work touches them:

| File | Content |
| --- | --- |
| [docs/STATUS.md](docs/STATUS.md) | What is done, untested or open, and questions for the user. Read it first |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Layers, threads, windows, saved files, how to add something |
| [docs/DESIGN.md](docs/DESIGN.md) | The two interfaces, sizes, colors and the parts new pages are made of |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Known weak points, preparation for the future and ideas, nothing decided yet |

## Goal

This is the user's own application, not just a port. It started as a Rust port of a Python program (GPL-3.0, credited
in the README). The port is the finished first step, now the user builds their own product with their own features.

- The original is a starting point, not a limit. Matching it further is not a goal by itself.
- It has to stay light: old processors, no graphics card, many game clients next to it. Nothing is drawn or checked
  more often than needed.
- "Roblox Account Manager", the icon and version 0.1.0 are temporary.

## Rules

- The user writes in Turkish; answer in Turkish. Code, comments, commits and the log are in
  English. The interface is English and Turkish, a new text needs both (`src/core/turkish.txt`).
- Two interfaces, chosen at the first start and in Settings > General: Classic (the look of the original, do not change
  it without being asked) and Modern. New features have to fit into both. Classic stays the one that is marked at the
  first start, the user decided that.
- Nothing of the original author is shown in the program: no name, links, icon or donations. Do not bring them back.
- The license stays GPL-3.0 and the one credit line in the README stays, the license needs it.
- Before the user decides about a feature, explain what it does in plain words. Show changes of the interface with
  pictures (scale 2).
- Say what was not tested. Real Roblox accounts and a real Windows desktop can not be tried from here.
- The repository is public: no cookies, real account names or personal details in code, pictures or commits.

## Decisions that differ from the original on purpose

- The user removed the Account Creator, the Roblox downloader and the WebSocket server. A different way for other
  programs to control this one may come later. The Headless Manager stays.
- Boxes at the accounts are only shown while Multi-Select is pressed, the user finds them ugly otherwise. Selecting with
  the mouse is always on and has no setting.
- There is no loading screen, in both interfaces. The program begins with its main window, the user decided that.
- "Wipe All Data" deletes only known files of the program.
- A problem that can pass, above all right after Windows has started, never turns a setting off. Multi Roblox waits for
  Roblox to close, the tray icon and the grid keys are tried again for a minute.
- One copy of the program for each data folder (`src/features/instance.rs`), a second one shows the first and ends.
- A file that is there but cannot be read is never overwritten (`src/core/atomic.rs`).
- Passwords and cookies are copied with `core.copy_secret`, which keeps them out of the clipboard history.
- Secrets for other programs (`bw`) never go into arguments, only into the environment or the input.
- No Selenium or ChromeDriver. The format of saved and encrypted files stays the one of the original. The data folder is
  `%LOCALAPPDATA%\RobloxAccountManager`, the folder of the original is not touched.

## Commands

| Command | |
| --- | --- |
| `cargo test --lib --locked` | All tests, also on Linux |
| `cargo check --all-targets --locked --target x86_64-pc-windows-gnu` | Windows check from Linux, needs mingw-w64 |
| `cargo build --locked --target x86_64-pc-windows-gnu` | Windows program for Wine |
| `tools/pictures.sh <folder> [scale] [part]...` | Pictures of all windows, without a screen |
| `tools/compare.py <before> <after>` | Which pictures have changed |
| `tools/previews.sh` | Pictures of both interfaces for the first start, stored in `assets/interface` |
| `tools/sheet.py <output> <columns> <picture>...` | Several pictures in one |
| `tools/wine.sh <exe> <folder> [settings] < steps` | Clicks through the Windows program with Wine |
| `tools/demo.py <folder>` | Data folder with invented accounts |

The Python tools are started with `python3` and need Pillow. The program takes `--data-dir <folder>`, use it so real
data is never touched. Pushing starts `.github/workflows/build.yml`, which tests and builds the exe on real Windows.

## Working

1. `git status` first, then read `docs/STATUS.md`.
2. Before a change of the interface take pictures: `tools/pictures.sh target/before`. Afterwards compare them. Always
   different are only the times in the console (`page5`, `n_console`, `n_small_Console`) and the path of the data folder
   (`s_3_misc`, `n_misc`). Everything else in Classic has to be the same.
3. Tests are in the file they belong to. Every fixed bug gets one.
4. Run the tests and the Windows check before a commit. Commit and push after every small step.
5. Update these notes in the same commit when a decision, the structure or the state has changed.

## Style

- A `//!` sentence for every module, short plain comments, no abbreviations, lines up to 120 characters.
- Do not run plain `cargo fmt`, it changes files that are formatted by hand. Only edited files:
  `rustfmt --edition 2024 --config-path rustfmt.toml --config skip_children=true <files>`. Look at the difference, in a
  file that was formatted by hand use `--check` and change only your own lines.
- All unsafe code is in `src/platform/windows`, with stand-ins in `src/platform/other`.
- Commit messages: one sentence in the imperative, then why and what the user notices.
