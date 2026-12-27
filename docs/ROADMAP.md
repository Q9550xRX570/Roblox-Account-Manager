# Weak points, preparation for the future and ideas

Result of a short review by reading the code in December 2026. Nothing here was tried against real servers, and not every
file was read. The user has decided about none of it yet. Remove what is done. Order inside a part: most useful first.

## Weak points found in the code

| | Where | What happens | Possible fix |
| --- | --- | --- | --- |
| 1 | `features/auto_rejoin.rs`, `check` | A refused cookie, a limit (429) and no internet all are `Unknown`. The account stays "ACTIVE" for ever although nothing is watched | Let `api::presence` return why, show "Sign in again" or "Waiting" |
| 2 | `features/auto_rejoin.rs`, `follow`, `first_client` | "Check internet before launch" is off at first. If the client is closed during an outage, the launches fail 5 times and watching stops for good | Do not count failures without internet, wait longer each time |
| 3 | `roblox/api.rs`, `presence` | Every check asks for a new CSRF token and for one account only, and does not slow down after 429. Many accounts can reach the limit | Keep the token until it is refused, ask for several accounts in one request, respect `Retry-After` as `private_servers.rs` does |
| 4 | `features/updater.rs` | The checksum comes from the same release as the exe. It finds damaged files, not a stolen GitHub account | Sign releases with an own key (minisign or ed25519), public key in the program, private key never in the repository. Has to be in the first release |
| 5 | `accounts/encryption.rs` | PBKDF2-SHA1 with 100,000 rounds is weak by the standards of today. A short password can be guessed when the file is stolen | New format with Argon2id beside the old one, see below |
| 6 | `accounts/encryption.rs`, hardware method | The key is made from values every program on the computer can read. It protects a copied file, not against malware | Windows DPAPI as additional layer. Say in Setup what it protects from |
| 7 | `features/browser/session.rs` | During sign-in the browser has a debugging port on this computer. Other local programs could use it in that time | `--remote-debugging-pipe` for Chromium browsers |
| 8 | `features/chromium.rs` | The download is only protected by HTTPS, and snapshots are test builds without automatic updates | Prefer installed browsers, warn when the build is old, or use Chrome for Testing |
| 9 | `.github/workflows/build.yml` | Actions are used by tag (`@v4`), nobody checks the dependencies for known problems | Pin them by commit, add `cargo audit` and Dependabot |

Looked at and fine: cookies are not sent on to another address after a redirect (ureq removes them), unpacking cannot leave
its folder, Handle64 needs the signature of its maker, logs hide cookies and passwords, files are replaced as a whole.

## Preparation for the future

1. **Roblox changes something.** Addresses, names of mutexes and patterns of logs are spread over many files. Collect them
   in one module, and add a page that tests each one and says which part does not work any more.
2. **Saved files get a version.** Without one, a new format can not be told from a damaged file. Needed before points 5
   and 6. An old file is copied before it is changed, and a file from a newer version is never overwritten.
3. **Releases.** Signed updates, going back to the version before when the new one does not start, a list of changes. A
   signature for the exe costs money, without it Windows warns.
4. **Same tools for everybody.** `rust-toolchain.toml`, updates of dependencies once a month, never just before a release.
5. **Languages.** All texts are in the code. Collect them before there are more, then Turkish is possible.

## Ideas for features, not decided

- **Launch presets**: a name for accounts, game and server, started with one click. Small, fits into both interfaces.
- **Overview of all clients**: running time, memory, last rejoin and reason, buttons to close or join again.
- **Notifications** from Windows when an account needs a new sign-in or Auto-Rejoin has stopped.
- **Take over accounts** from the folder of the original program.
- **Schedule**: start and close presets at a time, useful with less power at night.
- **Limits for each preset**: frames per second and memory for accounts that only wait.
- **Automatic backup** with a password, the last few are kept.

## Suggested order

1. Try the program with a real account, `docs/STATUS.md`. 2. Weak points 1 to 3. 3. Version in saved files.
4. Launch presets. 5. Signed updates, name and icon, first release.
