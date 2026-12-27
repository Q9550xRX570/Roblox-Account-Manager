# State of the work

Keep this short: remove what is finished and settled, the history is in git.

## Done

- The features of the original, except the ones the user removed (see `AGENTS.md`).
- Classic with a wider account list, and Modern with its own menu, bar and all pages except Setup.
- Own temporary name, icon and data folder. No connection to the original author in the program.

## Not finished

- Modern: the dialogs, the password window and Setup still have the classic arrangement, only with round corners. The
  user was asked whether they should follow.
- No release is published. The updater looks at the releases of this repository, asset
  `RobloxAccountManager-v<version>.exe`, and needs a checksum.

## Not tested

- Real Roblox servers and real accounts: launching, Auto-Rejoin, cookie checks, Multi Roblox, Headless Manager.
- Browser sign-in (`src/features/browser`) was only tried with headless Chromium. Chrome and Edge use the same protocol,
  Firefox uses WebDriver BiDi and was never tried.
- Video backgrounds (`src/platform/windows/video.rs`) and showing the window again from the tray, by a person on real
  Windows. Wine can not play the test video, the test in that file runs in GitHub Actions.
- Backgrounds with a picture or video together with Modern.
- Pictures not compared with the original: password window, games list and favorites.

## Questions for the user

- Final name and icon. "Kovan" was suggested, there was no answer yet.
- Whether Modern becomes the default. Classic is the default now.
- A Discord link: `DISCORD` in `src/ui/pages/accounts/mod.rs`, only Classic has a place for it.
- Which own features come first.

## Ideas that were mentioned, not decided

- A limit for the pictures per second of GIFs and videos.
- Taking over the accounts from the data folder of the original.
- A new way for other programs to control this one, in place of the WebSocket server.

## Measured

Drawing one frame of 1000 x 620 took 0.6 to 1.1 ms in Classic and 2.5 to 3.8 ms in Modern (development build, cloud
machine). Frames are only drawn when something changes. GitHub Actions fails when the idle program uses more than 2 s of
processor time in 20 s.
