# State of the work

Keep this short: remove what is finished and settled, the history is in git.

## Done

- The features of the original, except the ones the user removed (see `AGENTS.md`).
- Classic with a wider account list, and Modern with its own menu, bar, pages, dialogs, password window and Setup.
- The interface is chosen at the first start with a picture of each one. People who already use the program are asked
  once as well.
- Launch presets: accounts and a game with a name, in the menu of the button that joins. At most 20. While several
  accounts are launched one after the other, the same menu has "Stop Launching".
- The button that joins works with a Place ID, a user, a Job ID or a small server. Its menu decides which one, the choice is
  saved (`join_button`). Picking does not join yet. For a user the box of the game becomes one for the name, its arrow has
  the last ten users, and the icon beside it opens the friends of the account, who plays is first.
- Favorites can have a name of the user. The heart at the Place ID, in both interfaces, has a menu: the newest 15 favorites,
  saving, renaming or removing the game in the boxes, and all favorites. Right-click in the Games Selector does it as well.
  The own name is also shown at the accounts and in the recent games. `name` stays the one on Roblox, which changes often.
- Several accounts are selected like files, always: a frame drawn with the mouse, Ctrl, Shift and Ctrl+A. The button
  Multi-Select shows a box at every account until it is pressed again. With more than one a bar at the bottom of the list
  sends them together: to one public server with room for all, a game, a user or a private server.
- The page Clients: every open client with its account, game, time, memory, processor, graphics memory (VRAM) and ping, to
  close it or to join again. It only looks while it can be seen. VRAM can be turned off in Settings > Roblox > Performance.
- Join Lowest Ping, the fifth way of the button that joins: all selected accounts go to the public server with room for them
  that answers this computer the fastest. Settings > Roblox > Servers says how many are compared and which ping is enough,
  and whether servers with few players (usual) or full ones are preferred (`nearest_prefers`).
- Same Server and Join Lowest Ping look where several accounts end up, send who is somewhere else again and take another
  server when there is no room. A window shows the state of every account and stops it. How often: Settings > Roblox >
  Servers. Made for Forsaken (Place ID 18687417158), works with every game.
- Connect Accounts (menu of several accounts): the others send a connection request to one of them, which accepts. Only
  between saved accounts and at most ten, never make it work with strangers. A check of Roblox ends it.
- FPS and graphics of Roblox (Settings > Roblox > Performance), with lower values for accounts marked Low Performance in
  their menu. Written before each launch, when the values change after the last client had ten seconds to read them.
- Automatic backup (Settings > Misc): once a day when the accounts have changed, to a chosen folder, the newest five that it
  made itself are kept. Its password is protected by the Windows account (DPAPI) in `auto_backup.json`.
- Anti-AFK can be limited to chosen accounts. It still brings their windows to the front for a moment.
- Schedule (menu of the button that joins): presets start and end at times on chosen days while the program is open. Up to
  ten minutes late after the computer was asleep. Only clients are closed that the schedule started since the program is open.
- Presets start from the menu of the icon next to the clock and from shortcuts on the desktop (`--preset <name>`). When the
  program is open already, the second copy hands the name over in `start_request.json`.
- Notifications of Windows, off from the start: an account has to sign in again, or Auto-Rejoin has given up. Several at
  once are one notification.
- Bitwarden (`features/bitwarden.rs`), with its command line program `bw`: Add Account > Bitwarden signs in with entries,
  updates or copies passwords, the menu of an account saves its password there. The master password is never saved, the
  key is forgotten after 15 minutes without use.
- Turkish and English, Settings > General > Language. English is the usual one. The log stays English.
- Own temporary name, icon and data folder. No connection to the original author in the program.

## Not finished

- No release is published. The updater looks at the releases of this repository, asset
  `RobloxAccountManager-v<version>.exe`, and needs a checksum.
- The check "are you a person" of Roblox ends on a 404 page at many logins (`/tr/captcha_close?status=...`), seen by the
  user with Add Account and with Bitwarden.
  - Known: it is `/px/captcha_close`, the last page this check (HUMAN, before PerimeterX) has for browsers inside of apps.
    Roblox takes `px` for a language. In the mode for apps the login page never hears the result, passed or not. People
    had the same problem with usual browsers at the sign-up of Microsoft, which has the same check.
  - Not known: what turns this mode on. The console shows it, in lines that begin with "Sign-in with"
    (`features/browser/trace.rs`). The user sends them after a failed login.
  - A browser with `--remote-debugging-port=0` tells every page that a program controls it (`navigator.webdriver`), the
    same browser started by hand does not. Measured with Chromium. Do not hide this, and never get around the check.
  - Until then the login page is opened and filled in again, the user presses the button.

## Not tested

- Real Roblox servers and real accounts: launching, Auto-Rejoin, cookie checks, Multi Roblox, Headless Manager.
- Join Lowest Ping measures with the web server of Roblox at the same place, because the servers of the games did not reply
  to a ping. The user says that it works now (January 2027), the lines of that log were not seen. Not tried: the ping of
  the Clients page, which is measured the same way.
- "Full" as the preferred server of Join Lowest Ping: how often the last place is gone before Roblox has started. The lists
  were seen: in Forsaken the 500 fullest servers that are not full all had 8 of 9 players, in Blox Fruits 9 to 11 of 12.
- Same Server with real accounts: how long the presence shows the old server, what a client does when its server is full
  (it may wait in place of going somewhere else, then it counts as "not in the game" after three minutes), and whether the
  answer "full" has the numbers 5, 6 or 22. The list of servers of Forsaken was seen: 9 places, 93 of 100 had two players.
- VRAM on the Clients page (`platform/windows/counters.rs`): reading counters is tested in GitHub Actions, but there is no
  graphics card. Compare with "Dedicated GPU memory" in the details of the Task Manager.
- Turkish on real Windows: the menu of the tray icon, notifications and the windows for files. Rare error messages were
  translated but not all of them were seen.
- From the second review of January 2027, only on real Windows: the tray icon is gone at once at the end, the explanation
  when no program opens `roblox-player` links, and an update window that stays while it downloads.
- The badge of Roblox Premium: no public profile with it was found, `isPremium` was only seen as `false`. Its picture is
  drawn by hand, the original is on an address that is blocked here.
- Maximizing the Modern window (`WindowRequest::ToggleMaximized`) on real Windows: the taskbar has to stay visible.
- On real Windows: a hardware that Windows tells only partly or late (`platform/windows/machine.rs`), an update that is
  interrupted (`<name>.old.exe` puts the program back when it is started), a message whose window below closes.
- Cookies that Roblox renews: only an invented answer was tried. The console says "Roblox has renewed the cookie of ...".
- How long games need to load on the computer of the user. Auto-Rejoin gives a client 90 seconds (`LOADING`) before "not
  in the game" counts. Before it closed slow ones again and again.
- Browser sign-in (`src/features/browser`) was only tried with headless Chromium. Chrome and Edge use the same protocol,
  Firefox uses WebDriver BiDi and was never tried.
- The start without the loading screen on real Windows: the main window has to come to the front and take the keyboard,
  also after the password window, and must not flash white. In Wine it does the first two, and what is behind it can be
  seen for about 30 ms before its contents.
- Round corners of the Modern windows, Windows 11 cuts them. Wine and the pictures do not show them, Windows 10 has none.
- The login page when Roblox is overloaded ("priority shed"): it is loaded again up to five times within a minute. Only
  tried with an own server.
- Filling in the login page of Roblox: Roblox shows two different ones. The newer one, with buttons for Google and
  Apple, has other names, there the fields are found by their place. The page itself was only seen in a picture.
  It is filled in until it stays, and sent once. The console says so when it does not work.
- After a login by hand the account is added on whatever page Roblox shows next. Before only some pages counted.
- Video backgrounds (`src/platform/windows/video.rs`) and showing the window again from the tray, by a person on real
  Windows. Wine can not play the test video, the test in that file runs in GitHub Actions.
- Backgrounds with a picture or video together with Modern.
- Modern dialogs on real Windows: they have no frame of Windows. Moving, closing and the keyboard work in Wine. Shadow,
  corners and several monitors with different scales were not seen.
- The games selector and the private servers with real contents, only invented ones were tried.
- The list of friends: the answers of Roblox were invented, names come from a second request.
- How a notification looks on real Windows, and whether it stays after its icon is gone.
- Bitwarden with a real vault and on Windows. The commands were read from `bw` 2026.11.2, the tests play it.
- Whether Roblox takes over the FPS and graphics from its file, and how long a client needs to read it.
- Connect Accounts with Roblox, its answers were invented.
- Launch presets, "Stop Launching" and the keyboard in lists and sliders on real Windows. Number fields, the account
  search and the menu of text fields work in Wine.
- Pictures not compared with the original: password window, games list and favorites (Classic).

## Questions for the user

- Final name and icon. "Kovan" was suggested, there was no answer yet.
- A Discord link: `DISCORD` in `src/ui/pages/accounts/mod.rs`, only Classic has a place for it.
- Which own features come first.

## Ideas that were mentioned, not decided

- A limit for the pictures per second of GIFs and videos.
- Taking over the accounts from the data folder of the original.
- A new way for other programs to control this one, in place of the WebSocket server.

## Measured

From the start of the program to the main window: 0.30 s, with the loading screen it was 0.87 s. From the password to
the main window: 0.08 s instead of 0.68 s (development build, Wine, cloud machine).

Drawing one frame of 1000 x 620 took 0.6 to 1.1 ms in Classic and 2.5 to 3.8 ms in Modern (development build, cloud
machine). Frames are only drawn when something changes. GitHub Actions fails when the idle program uses more than 2 s of
processor time in 20 s.
