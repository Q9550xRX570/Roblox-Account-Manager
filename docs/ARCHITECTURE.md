# Architecture

One program file, no runtime, no GPU. `src/main.rs` starts it, everything else is the library `ram`.

## Layers

```text
ui         windows, pages, dialogs, what buttons do
  features   what works in the background: launching, Auto-Rejoin, Anti-AFK, Multi Roblox, sign-in ...
    roblox     web API of Roblox, starting a client      theme   colors, saved themes, backgrounds
    accounts   saved accounts and their encryption
      net        HTTP      platform   Windows, with stand-ins for other systems
      core       settings, files, folders, failures, stopping threads
```

An upper layer uses the ones below it, never the other way round. The features do not know the interface: they get
closures from `App::new` and tell it with those that something has changed. Two small exceptions: `say!` and `redact`
are in `features/diagnostics.rs` and used everywhere, and `platform` returns `ui::glyphs::Smoothing`.

## Start and end

1. `main.rs` finds the data folder (`--data-dir`, then `RAM_DATA_DIR`, then the saved choice, then the default) and
   starts the log. It begins with the build, Windows and the main settings (`program::describe`), without any names.
2. `features/instance.rs` claims the folder. If another copy has it, that one comes to the front and this one ends.
3. `AccountStore::open` reads the accounts. Without the password it needs, `ui/unlock.rs` asks for it. It reads the
   interface and the colors of the theme itself, `App` does not exist yet.
4. `ui/host.rs` runs the event loop with `Program` (`ui/program.rs`), which goes from the password window to `App`.
   The main window is the first one after that, nothing is shown while the services start. The host paints a window
   before it becomes visible and shows the same frame again right after, because Windows forgets the hidden one.
5. `App::start_services` (`ui/actions/services.rs`) starts what the settings ask for, `stop_services` ends it and undoes
   changes at Windows or Roblox. Both have to know every service.
6. `ui/pages/setup.rs` is the first page while `is_needed` says so: it asks for the interface, with a picture of each
   one, and on a new data folder for the encryption. Who has chosen no interface yet is asked for it once.

## Interface

- egui lays out and gives shapes, `ui/raster.rs` paints them on the CPU and softbuffer shows them. There is no eframe.
  Text is drawn by `ui/glyphs.rs` like Windows does it.
- `Shell` in `ui/host.rs` is the border: the program returns a list of the windows it wants (`WindowSpec`), the host
  opens and closes real ones to match it. A dialog is a window as well.
- Controls have exact places (`area(x, y, width, height)`), the layouts of egui are not used.
- `App` = `Core` (what is shared: settings, accounts, services, dialogs, timers) + `Pages` (state of every page) +
  `MainWindow`. Pages and dialogs only get `&mut Core`.
- `style()` has the colors and which interface is shown. See [DESIGN.md](DESIGN.md).

A window is drawn after input, when an animation runs or when somebody asks for it. Nothing is drawn while the program
is idle, and a minimized window never.

## Threads

The interface has one thread and must never wait. Everything else goes through these:

| Need | Use |
| --- | --- |
| Something that changes the whole program, from a page | `core.act(\|app\| ...)`, runs after the frame |
| Work that takes time (web, files, Windows) | `core.tasks.run(name, work, done)`, `done` gets the `App` |
| News from a thread that keeps running | `tasks.post(\|app\| ...)`, or `tasks.refresh()` to draw again |
| Later | `core.after(delay, ...)`, or `core.restart_timer(name, ...)` when the last one replaces the others |

Threads that keep running belong to a service in `features` and use `Stop` (`core/stop.rs`) for their pauses, so they
end at once.

## Launching

Every start of a game goes through `features/launching.rs`, one client at a time:

1. `gate`: Multi Roblox says when the next client can start.
2. `prepare`: the saved Roblox settings are written.
3. `roblox/launch.rs` gets a ticket with the cookie and starts the chosen launcher.
4. The store remembers the launch. `features/clients.rs` (`Owners`) finds out from it and from the logs of Roblox which
   client belongs to which account. Headless Manager, window titles, activity and Auto-Rejoin depend on that. A client
   that was started outside of the program is only a guess at first: close or hide it only with `Owner::is_sure`.
5. Launches of the schedule are remembered with their number (`Scheduled`), so its end closes them and no others.
   Auto-Rejoin goes on with the session of whoever has launched last.

## Lowest ping

The `ping` in the list of servers is the one of the people who play there, so it says nothing about this computer. Instead
`roblox/servers.rs` asks for the address of a server like a client that wants to join (`join-game-instance`, not documented,
with the cookie of the first account), and `features/server_ping.rs` measures it. `features/nearest.rs` does that one
server after the other, with a pause and a limit, and only when the user presses the button. Servers whose addresses begin
the same are at the same place and are measured once in 30 seconds.

The servers of the games did not answer a ping when it was tried. So `features/server_ping.rs` measures how long the web
server of Roblox at the same place needs to accept a connection, nothing is sent to it. Without its answer, or for an
address that is not of Roblox, it is a usual ping. A connection in less than a millisecond does not count, a filter or VPN
on the computer has accepted it. The Clients page measures the same way. When nobody answers, nothing is launched and the
log has the reasons and the ping of www.roblox.com to compare.

The setting `nearest_prefers` decides which end of the list is compared. For full servers (`Prefer::Full`):

- Up to three pages are read from the full end. Many accounts only fit into servers of the other end. Those only count when
  all accounts fill them, or leave one place, because nobody has seen what is in between. Without one nothing is launched.
- Pings within 10 ms are the same, then the fuller one wins. A single account takes a server with two free places first.
- Full servers do not end the search, and the chosen one is asked again when others were measured after it.

## Same server

`features/same_server.rs` brings several accounts into one public server, for "Same Server" and "Join Lowest Ping" while
Multi Roblox is on. It sends all of them, then asks for the presence of every account with its own cookie, one after the
other. What it goes by:

- A client without a game loads for up to 180 seconds. Another server only counts when it is not the one from before the
  launch (Roblox shows that for a while), or after 90 seconds, and at the second look in a row.
- No answer is no reason to close anything. Such an account is "could not be checked".
- Who is apart is closed and sent to the same server once more, unless Roblox says it is full (`servers::has_room`, the same
  question as for the lowest ping). After that all of them go to another server. The setting `same_server_tries` counts
  every time accounts are sent.
- Auto-Rejoin leaves the accounts alone meanwhile (`LaunchService::hold`). "Stop Launching" and the window stop it.

## Cookies

Roblox renews the cookie of an account every few hours or days with any of its answers, and refuses the old one some
months later. `net.rs` sees the new one and tells who listens (`watch_cookies`), the store saves it in place of the old
one. So a cookie is only sent with `Request::cookie`, and read from the store right before it is used.

## Failures

`Outcome<T>` with a `Failure` (`core/result.rs`): a stable code, a title and a sentence for the user, details for the
log. `core.show_failure` shows it. `say!("[ERROR] ...")` writes to the Console page and the log, `redact` takes cookies,
passwords and links out of both. Problems that can pass are tried again and never change a setting.

## Saved files

All in the data folder. The formats are the ones of the original, do not change them. Only `favorites.json` has one more
field, `custom_name`, which may be missing.

| File | Written by |
| --- | --- |
| `saved_accounts.json`, `.bak` | `accounts/store.rs`, encrypted with the computer or a password |
| `encryption_config.json` | `accounts/encryption.rs` |
| `ui_settings.json` | `core/settings.rs`, all settings |
| `groups.json`, `recent_games.json`, `recent_users.json`, `favorites.json`, `auto_rejoin.json` | their feature, `core/file.rs` |
| `auto_backup.json` | `features/auto_backup.rs`, contains a protected password |
| `schedule.json` | `features/schedule.rs` |
| `start_request.json` | `features/start_request.rs`, only for a moment when a shortcut starts a preset |
| `presets.json` | `features/presets.rs`, not in the original |
| `RobloxSettings.json` | `features/roblox_settings` |
| `themes/`, `avatar_cache/`, `Chromium/` | `theme/library.rs`, `features/avatars.rs`, `features/chromium.rs` |
| `logs/`, `crash_logs/` | `features/diagnostics.rs` |
| `data_format.json` | Nobody yet. `core/format.rs` refuses a folder whose format is newer than this version knows |

Write files only with `core/atomic.rs` or `Stored`: a file is replaced as a whole, tried again when another program has
it open, and never overwritten when it could not be read. Damaged settings and lists are moved to `<name>.corrupt`,
damaged accounts stay untouched and the backup is used.

A new way of encryption is written in this order: `saved_accounts.json.bak`, `encryption_config.json`,
`saved_accounts.json`. The settings have the only salt, and like this one of the two account files always fits them.
`atomic::testing::refuse` lets any of these writes fail in tests.

## Languages

The program works with English texts, also in the log, in failures and in saved files. They are translated where they are
painted: everything that goes through `ui/text.rs`, tooltips, menus, names of windows, notifications and the menu of the
tray icon asks `core/language.rs`. All texts are in `core/turkish.txt`, one line each: `English => Turkish`.

- `{0}`, `{1}` are values, in any order. `{0!}` is a value that is a text of the program itself and is translated too.
- A message of several paragraphs or lines is translated piece by piece when there is no entry for the whole.
- Names and notes of the user are painted inside of `verbatim`, entries of menus have `.name()`.
- What is missing stays English. The test `everything_is_there_in_turkish` opens all pages and dialogs and names it.
- `PICTURES_LANGUAGE=tr tools/pictures.sh target/tr` takes the pictures in Turkish, `output.txt` has missing texts.
- Details of an error, the log and messages from before the settings are read (`main.rs`) stay English.

## How to add something

**A text.** Write it in English where it is needed and add its line to `core/turkish.txt`.

**A setting.** Add a line to the section in `src/ui/pages/settings`: `form.setting(key, default, name, hint)` or
`form.number(Number { .. })`. It is saved by itself and looks right in both interfaces. Read it with
`settings.flag/text/integer/number`, always with the same default.

**A service.** A type in `src/features` with `start` and `stop`, a field in `Core`, created in `App::new`, started and
stopped in `ui/actions/services.rs`. `features/ram_boost.rs` is the smallest example.

**A saved file.** Use `Stored`, and add its name to `FILES` or `FOLDERS` in `features/profile.rs`, otherwise "Wipe All
Data" forgets it.

**A page.** A variant of `Page` with name and icon, a module in `ui/pages` with its state in `Pages`, its place in
`features/categories.rs`, `show` for Classic and `cards` for Modern, and a picture in `examples/screens.rs`.

**A dialog.** A type with the trait `Dialog` (`ui/dialogs/mod.rs`), opened with `core.open(...)`. Questions and messages
exist already: `core.ask`, `core.show_info`, `core.show_error`. In Modern it has no frame of Windows (`framed` of its
`WindowSpec`) and starts with `modern::frame` (`ui/dialogs/modern.rs`), which draws head and × and moves the window.
Add it to `all()` in the tests of that file and to `examples/screens.rs`.

**Something from Windows.** The function in `src/platform/windows`, the same one in `src/platform/other` and, when tests
need it, in `src/platform/fake.rs`.

## Tests

- `platform::fake::World` plays Windows with Roblox clients, windows, locks and logs. Features are tested with it.
- `net::testing::set` answers web requests of the thread that called it. All others fail like without internet, so no
  test ever talks to Roblox.
- `ui::headless::Stage` runs the whole program without a window: `click`, `write`, `scroll`, `wait`, and
  `testing::stage(folder)` with three accounts. Positions are the ones of the picture at scale 1.
- GitHub Actions runs the tests on real Windows, starts the program, opens it twice and measures it when it is idle.
