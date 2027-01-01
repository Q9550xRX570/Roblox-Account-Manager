# Weak points, preparation for the future and ideas

Result of a short review by reading the code in December 2026. Nothing here was tried against real servers, and not every
file was read. The user has decided about none of it yet. Remove what is done. Order inside a part: most useful first.

## Weak points found in the code

| | Where | What happens | Possible fix |
| --- | --- | --- | --- |
| 4 | `features/updater.rs` | The checksum comes from the same release as the exe. It finds damaged files, not a stolen GitHub account | Sign releases with an own key (minisign or ed25519), public key in the program, private key never in the repository. Has to be in the first release |
| 5 | `accounts/encryption.rs` | PBKDF2-SHA1 with 100,000 rounds is weak by the standards of today. A short password can be guessed when the file is stolen | New format with Argon2id beside the old one, see below |
| 6 | `accounts/encryption.rs`, hardware method | The key is made from values every program on the computer can read. It protects a copied file, not against malware | Windows DPAPI as additional layer. Say in Setup what it protects from |
| 7 | `features/browser/session.rs` | During sign-in the browser has a debugging port on this computer. Other local programs could use it in that time | `--remote-debugging-pipe` for Chromium browsers |
| 8 | `features/chromium.rs` | The download is only protected by HTTPS, and snapshots are test builds without automatic updates | Prefer installed browsers, warn when the build is old, or use Chrome for Testing |
| 9 | `.github/workflows/build.yml` | Actions are used by tag (`@v4`), nobody checks the dependencies for known problems | Pin them by commit, add `cargo audit` and Dependabot |
| 10 | `ask_token` in `roblox/api.rs` | The token for changes is taken from the refusal of the sign-out address. If Roblox ever did not refuse it, the account would be signed out | Send the wanted request without a token first, its refusal has one as well. Needs a try with a real account |

Presences are asked for one account at a time on purpose: Roblox shows the game of an account to the account itself, but
not always to others. One request for several accounts would close clients that are fine.

Looked at and fine: cookies are not sent on to another address after a redirect (ureq removes them), unpacking cannot leave
its folder, Handle64 needs the signature of its maker, logs hide cookies and passwords, files are replaced as a whole.

## Review of January 2027

All code was read, and everything that was found is fixed. What only real Windows can show is in `STATUS.md`.

Real answers of Roblox that need no account have the fields the code expects (names, users, places, games, servers, charts,
search). Friends, presence, connections and private servers need a cookie and were not compared.

A second list came from another AI. Every point was compared with the code, the real ones are fixed. Left open on purpose:

- With "Limit FPS and Graphics" and saved Roblox settings that contain the same values, the saved ones are in the file for
  a moment at every launch. A client that starts right then could read them.
- `quarantine` keeps only the newest `.corrupt` file of each name.
- Private servers take their token like point 10.

## Preparation for the future

1. **Roblox changes something.** Addresses, names of mutexes and patterns of logs are spread over many files. Collect them
   in one module, and add a page that tests each one and says which part does not work any more.
2. **A new format of saved files.** This version already refuses a data folder whose `data_format.json` names a newer
   format (`src/core/format.rs`), so going back to an older version can not destroy anything. The version that changes a
   format, for points 5 and 6 for example, copies the old files, writes that file and then converts them.
3. **Releases.** Signed updates, going back to the version before when the new one does not start, a list of changes. A
   signature for the exe costs money, without it Windows warns.
4. **Same tools for everybody.** `rust-toolchain.toml`, updates of dependencies once a month, never just before a release.

## Ideas for features, not decided

- **Less stutter with more than five games** on 6 GB of graphics memory. Nobody has measured the cause. The
  Clients page shows the graphics memory of every client now, decide with its numbers. "Boost Roblox RAM Limit"
  can be a cause itself: every 15 seconds it pushes the memory of big clients out.
- **Quick Sign-in** of Roblox, where another device confirms the login, as a way without the check in the browser.
- **More for launch presets**: a place of their own in Modern.
- **Take over accounts** from the folder of the original program.

## Suggested order

1. Try the program with a real account, `docs/STATUS.md`. 2. Signed updates, name and icon, first release.
