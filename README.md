# Roblox Account Manager, native Rust edition

A fast, native Windows port of
[Evanovar's Roblox Account Manager](https://github.com/evanovar/RobloxAccountManager) 2.7.5.
The interface and the saved files are the same as in the original. It is one program file without Python, Qt
or Selenium.

> **Work in progress.** See [what is missing](#what-is-missing) before you switch.

## Features

- Accounts with groups, notes, drag and drop, search, avatars and cookie checks
- Launch one or many accounts into a game, a private server or a small server, or join a user
- Games list, favorites and private servers
- Auto-Rejoin, Anti-AFK with recorded keys, Multi Roblox and the Headless Manager
- Window grid with a shortcut, window titles with account names, RAM limit, Roblox downloader
- Editor for the settings of Roblox
- Themes with an editor, pictures and GIFs behind the interface, import and export
- Encryption bound to the computer or to a password, backups with a password
- WebSocket server for scripts

## What is missing

- Signing in with a browser: adding accounts, Browser Home, User:Pass import and the Account Creator.
  Accounts can be added by cookie or from a backup.
- The icon in the system tray and the loading screen
- Videos as a background

## Download

Every change is built by [GitHub Actions](../../actions/workflows/build.yml). Open the newest successful run and
download **EvanovarRAM** at the bottom of the page.

The program uses the same data folder as the original (`%LOCALAPPDATA%\Evanovar\RobloxAccountManager`).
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

## License and credits

[GPL-3.0](LICENSE), like the original. The design, the features and the assets come from
[evanovar](https://github.com/evanovar) and the contributors of the original, which was inspired by the Roblox
Account Manager of [ic3w0lf22](https://github.com/ic3w0lf22/Roblox-Account-Manager).

This project is not affiliated with Roblox Corporation. Several clients at once, automation and changed clients can
be against the rules of Roblox. Use it at your own risk.
