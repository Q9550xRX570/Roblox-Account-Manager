# Roblox Account Manager

A fast, native Windows program to manage several Roblox accounts. The name is temporary.
It is one program file without a runtime to install.

> **Work in progress.** See [what is missing](#what-is-missing) before you use it.

## Features

- Signing in with Chrome, Edge, Firefox or Chromium, by cookie or from a list of names and passwords
- Accounts with groups, notes, drag and drop, search, avatars and cookie checks
- Launch one or many accounts into a game, a private server or a small server, or join a user
- Games list, favorites with names of your own, and private servers
- Auto-Rejoin, Anti-AFK with recorded keys, Multi Roblox and the Headless Manager
- Window grid with a shortcut, window titles with account names, RAM limit
- Editor for the settings of Roblox
- Themes with an editor, pictures, GIFs and videos behind the interface, import and export
- Two interfaces: Classic, and Modern with account cards and a bar that starts them
- Encryption bound to the computer or to a password, backups with a password

## What is missing

- Tests with real Roblox accounts on Windows. Expect small problems and report them.

## Download

Every change is built by [GitHub Actions](../../actions/workflows/build.yml). Open the newest successful run and
download **RobloxAccountManager** at the bottom of the page.

The accounts are saved in `%LOCALAPPDATA%\RobloxAccountManager`.
Make a backup before you try it with your real accounts. Your cookies give full access to your accounts, never
share them.

## Build

Install [Rust](https://rustup.rs), then:

```
cargo build --release
```

The program is `target/release/roblox-account-manager.exe`. `cargo test --lib` runs the tests, also on Linux.

| Folder | Content |
| --- | --- |
| `src/core` | Settings, files, folders, errors |
| `src/accounts` | Saved accounts and their encryption |
| `src/roblox` | The web API of Roblox and starting the client |
| `src/features` | Everything that works in the background |
| `src/platform` | Windows itself, with stand-ins for other systems |
| `src/theme` | Colors and saved themes |
| `src/ui` | Windows, pages and dialogs |
| `tools` | Invented accounts, pictures of the interface, trying the program with Wine |

[Architecture](docs/ARCHITECTURE.md) and [design](docs/DESIGN.md) explain how it works.

## License and credits

[GPL-3.0](LICENSE). This is a modified version, rewritten in Rust in 2026, of
[RobloxAccountManager](https://github.com/evanovar/RobloxAccountManager) by evanovar and contributors.

This project is not affiliated with Roblox Corporation. Several clients at once, automation and changed clients can
be against the rules of Roblox. Use it at your own risk.
