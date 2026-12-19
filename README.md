# Roblox Account Manager

Clean-room, security-first, Windows-native **Roblox Account Manager** written in pure Rust (`egui`/`eframe` + `glow`).

> [!IMPORTANT]
> This project performs **zero** memory injection, process patching, scripting, automation, or anti-cheat tampering. All Windows API usage is restricted to a documented allowlist enforced automatically in CI.

## Features

- **Encrypted multi-account vault (`RAMV1`)**: Envelope encryption (`XChaCha20-Poly1305` + `zeroize`) wrapped by Windows DPAPI by default or an optional `Argon2id` master password KEK, with atomic writes and portable encrypted backups.
- **Roblox API integration (`reqwest` + `rustls-tls`)**: Cookie validation, automatic CSRF retry, short-lived auth-ticket exchange, presence polling, avatar headshots, game metadata, and `roblox-player:` launch URI generation (PlaceId, JobId, or private/VIP server links).
- **Opt-in multi-instance support**: Holds a benign user-mode named mutex (`ROBLOX_singletonMutex` via `CreateMutexW`) *before* launching Roblox. Never inspects or modifies running Roblox processes.
- **Window tiling manager**: Arranges visible Roblox windows across monitors (`Grid`, `Horizontal`, `Vertical`, `Cascade`) with configurable gaps.
- **Organization & themes**: Account groups, tags, search/filtering, inline notes, idle auto-lock, and three themes (`Dark Slate`, `Light`, `Midnight (High-Contrast)`).

## User Guide

### Installation

Download assets from [GitHub Releases](https://github.com/Q9550xRX570/Roblox-Account-Manager/releases):

- **Installer (recommended)**: `roblox-account-manager-v<version>-x86_64.msi`
  - Per-user installation under `%LOCALAPPDATA%\Programs\Roblox Account Manager\` (no UAC elevation required, no background services, no scheduled tasks, no `PATH` modifications).
  - Creates a Start Menu shortcut under **Roblox Account Manager**.
  - Supports silent install: `msiexec /i roblox-account-manager-v<version>-x86_64.msi /qn`.
- **Portable**: `roblox-account-manager-v<version>-x86_64-portable.zip`
  - Extract `ram-app.exe` anywhere and run it directly.

Verify integrity against `SHA256SUMS.txt`:

```powershell
Get-FileHash -Algorithm SHA256 .\roblox-account-manager-v0.1.0-x86_64.msi
Get-Content .\SHA256SUMS.txt
```

> [!NOTE]
> Until SignPath Foundation OSS code signing is active, Windows SmartScreen may warn on unsigned binaries. Releases are scanned with Windows Defender (`MpCmdRun.exe`) during CI and never use UPX or executable packers.

### Quick Start

1. **Create or unlock your vault**: On first launch, choose **DPAPI** (default, unlocks automatically for your Windows user account) or **Master Password** (`Argon2id` KEK). Your vault is stored at `%LOCALAPPDATA%\RobloxAccountManager\vault.ramv1`.
2. **Import accounts**: Open the Import modal for single or bulk `.ROBLOSECURITY` import. Inputs are masked and cleared from memory after submission.
3. **Launch**: Select one or more accounts, provide a `PlaceId`, optional `JobId`, or private/VIP server link, and launch. Fresh auth tickets are exchanged on demand, passed via `roblox-player:`, and zeroized immediately.
4. **Opt-in Multi-Instance & Tiling**: Toggle **Multi-Instance Mode** in Settings *before* launching Roblox if you want multiple clients open simultaneously, then use the tiling toolbar (`Grid`, `Horizontal`, `Vertical`, `Cascade`).
5. **Backups & migration**: Switch between DPAPI and Master Password modes or export/import password-protected `.ramv1` backups from Settings.
6. **Uninstall**: Remove **Roblox Account Manager** via Windows **Settings → Apps**. Uninstalling removes the binary, Start Menu shortcut, and `HKCU\Software\RobloxAccountManager\Install` keys while **preserving** `%LOCALAPPDATA%\RobloxAccountManager\vault.ramv1`.

## Architecture

5-crate Cargo workspace:

- `ram-core` — Pure-Rust domain models, redacted `SecretString`, window tiling layout math, and `KeyProtector` trait.
- `ram-crypto` — Pure-Rust `RAMV1` envelope encryption (`XChaCha20-Poly1305` + optional `Argon2id` KEK + `zeroize`).
- `ram-roblox` — Pure-Rust async Roblox API client (`reqwest` + `rustls-tls`) and `roblox-player:` launch URI builder.
- `ram-win32` — Strict-allowlist Win32 integration (DPAPI, opt-in `ROBLOX_singletonMutex`, window tiling, `ShellExecuteW`) with Linux no-op stubs.
- `ram-app` — Desktop GUI (`egui`/`eframe` with `glow` backend), background Tokio worker, and `winres` PE metadata/icon (`build.rs`).

## Security Architecture & Win32 Allowlist Disclosure

- **Pure-Rust crypto & TLS**: Uses only `chacha20poly1305`, `argon2`, `zeroize`, `getrandom`, and `reqwest` with `rustls-tls`. OpenSSL and `native-tls` are banned by CI.
- **Zero `unsafe` outside `crates/ram-win32`**: Enforced via workspace lint (`unsafe_code = "deny"`) and CI audit.
- **Zero secret logging**: Secrets are wrapped in `SecretString` (always formatting as `[REDACTED]`). `tracing` defaults quiet HTTP/TLS crates (`hyper`, `reqwest`, `rustls`, `h2`) to `warn`, and cookie-like inputs are redacted before notice display.
- **No packers / full PE metadata**: Release builds use balanced settings (`lto = "thin"`, `strip = false`, no UPX) and embed `ProductName`, `FileDescription`, `CompanyName`, `FileVersion`, `LegalCopyright`, and an icon via `winres` to minimize antivirus false positives.
- **Strict public repository hygiene**: Never commit `.ROBLOSECURITY` cookies, authentication tickets, vault files, passwords, or `VT_API_KEY`. All automated API tests use offline `wiremock` fixtures.

### Allowed Win32 APIs (`crates/ram-win32` only)

Enforced by [`scripts/audit-win32-allowlist.sh`](scripts/audit-win32-allowlist.sh) along with an exact `windows-sys` feature allowlist:

- **DPAPI**: `CryptProtectData`, `CryptUnprotectData`, `LocalFree`
- **Opt-in Multi-Instance Mutex**: `CreateMutexW`, `ReleaseMutex`, `CloseHandle`
- **Window Tiling**: `EnumWindows`, `GetWindowThreadProcessId`, `GetClassNameW`, `GetWindowTextW`, `IsWindowVisible`, `IsIconic`, `ShowWindow`, `SetWindowPos`, `MonitorFromPoint`, `GetMonitorInfoW`
- **URI Launch**: `ShellExecuteW` (`roblox-player:` / `roblox://` schemes only)

Forbidden everywhere (blocked in CI): `OpenProcess`, `ReadProcessMemory`, `WriteProcessMemory`, `VirtualAlloc*`, `VirtualProtect*`, `CreateRemoteThread`, `DuplicateHandle`, `NtQuerySystemInformation`, `NtOpenProcess`, `NtReadVirtualMemory`, `NtWriteVirtualMemory`, `SetWindowsHookEx*`, `QueueUserAPC`, `SetThreadContext`, `GetThreadContext`, `SuspendThread`.

## Release Pipeline & SignPath OSS Signing Roadmap

The release workflow ([`.github/workflows/release.yml`](.github/workflows/release.yml)) runs on `v*` tags and manual `workflow_dispatch`:

1. Runs `AGENTS.md` line budget, `scripts/audit-win32-allowlist.sh`, formatting, Clippy, and workspace tests on Linux and native `windows-latest`.
2. Builds `ram-app.exe` (`--release --locked`, no UPX) and verifies embedded PE version metadata.
3. Packages `wix/main.wxs` via `cargo-wix` into a per-user `.msi` plus a portable `.zip`.
4. Scans both `ram-app.exe` and the `.msi` with Windows Defender `MpCmdRun.exe -Scan -ScanType 3` and writes `SHA256SUMS.txt`.
5. Runs an **opt-in VirusTotal v3 API scan** when `secrets.VT_API_KEY` is configured (skipped cleanly when unset; the key is never echoed or written to artifacts), emitting a CSV row in the `vt-tracking.csv` schema (`version,date_utc,artifact,sha256,mpcmdrun_result,vt_detections,vt_total,vt_permalink,notes`).
6. Uploads workflow artifacts on every run and publishes `.msi`, portable `.zip`, and `SHA256SUMS.txt` to GitHub Releases on `v*` tags.

### SignPath Foundation OSS Roadmap

This repository is prepared for [SignPath Foundation](https://signpath.org/) free open-source code signing:

- [x] Public repository under OSI-approved [`GPL-3.0-or-later`](LICENSE)
- [x] Auditable, reproducible GitHub Actions build pipeline (`release.yml`)
- [x] Security architecture, zero-injection policy, and Win32 allowlist disclosure in `README.md`
- [x] Per-user WiX installer (`wix/main.wxs`) with clean uninstall and no background services
- [ ] Apply for SignPath Foundation project enrollment and configure OIDC / GitHub Actions artifact signing step
- [ ] Publish signed `.msi` and `.exe` releases and record signed artifact hashes in `vt-tracking.csv`

## Local Verification & Build

```bash
# Enforce Win32 API allowlist and pure-Rust hygiene
bash scripts/audit-win32-allowlist.sh

# Run workspace checks & tests
cargo check -q --workspace
cargo test -q --workspace
cargo clippy -q --workspace --all-targets -- -D warnings

# Cross-check Windows MSVC target from Linux
cargo xwin check -q --workspace --target x86_64-pc-windows-msvc
```

On Windows with WiX Toolset v3 and `cargo-wix` installed:

```powershell
cargo build --release -p ram-app --locked
cargo wix --package ram-app --no-build --nocapture -I wix/main.wxs
& "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File target\release\ram-app.exe
```

## Local Windows Testing Checklist

Run this manual checklist on Windows 10/11 before promoting a release tag:

- [ ] Install `.msi` cleanly without UAC prompt (SmartScreen warning expected until SignPath signing is live; zero Defender quarantine).
- [ ] Verify Start Menu shortcut and embedded icon / PE `Properties → Details` metadata (`ProductName`, `FileDescription`, `CompanyName`, `FileVersion`).
- [ ] Create vault in **DPAPI** mode → add 2 test accounts → close and reopen app (verify automatic unlock and masked cookie UI).
- [ ] Migrate vault to **Master Password** mode → lock → confirm wrong password fails → unlock with correct password → export/import encrypted backup.
- [ ] Check **Dark Slate**, **Light**, and **Midnight (High-Contrast)** themes for readability and table density.
- [ ] Enable **opt-in Multi-Instance** before launching Roblox → launch Account 1 & Account 2 into a test place → verify both clients remain running.
- [ ] Test **Window Tiling** (`Grid`, `Horizontal`, `Vertical`, `Cascade`) on single and multi-monitor setups (including mixed DPI scaling).
- [ ] Uninstall via **Settings → Apps** → confirm binary, install directory, and Start Menu shortcut are removed while `%LOCALAPPDATA%\RobloxAccountManager\vault.ramv1` is preserved.

## Security Policy & Reporting

Please avoid opening public issues with live cookies, vault files, or exploit details. Report security concerns privately to the repository maintainers or open a minimal, secret-free issue describing the affected component.

## License

Licensed under the [GNU General Public License v3.0 or later](LICENSE) (`GPL-3.0-or-later`).
