# Roblox Account Manager

Clean-room, security-first, Windows-native **Roblox Account Manager** written in pure Rust (`egui`/`eframe` + `glow`).

> [!IMPORTANT]
> This project performs **zero** memory injection, process patching, scripting, automation, or anti-cheat tampering. All Windows API usage is restricted to a documented allowlist enforced automatically in CI.

## Architecture

5-crate Cargo workspace:
- `ram-core` — Pure-Rust domain models, redacted `SecretString`, window tiling layout math, and `KeyProtector` trait.
- `ram-crypto` — Pure-Rust envelope encryption (`XChaCha20-Poly1305` + optional `Argon2id` KEK + `zeroize`).
- `ram-roblox` — Pure-Rust async Roblox API client (`reqwest` + `rustls-tls`) and `roblox-player:` launch URI builder.
- `ram-win32` — Strict-allowlist Win32 integration (DPAPI, opt-in `ROBLOX_singletonMutex`, window tiling, `ShellExecuteW`) with Linux no-op stubs.
- `ram-app` — Desktop GUI (`egui`/`eframe` with `glow` backend).

## Win32 API Allowlist

Enforced by `scripts/audit-win32-allowlist.sh` (only inside `crates/ram-win32`):
- **DPAPI**: `CryptProtectData`, `CryptUnprotectData`, `LocalFree`
- **Opt-in Multi-Instance Mutex**: `CreateMutexW`, `ReleaseMutex`, `CloseHandle`
- **Window Tiling**: `EnumWindows`, `GetWindowThreadProcessId`, `GetClassNameW`, `GetWindowTextW`, `IsWindowVisible`, `IsIconic`, `ShowWindow`, `SetWindowPos`, `MonitorFromPoint`, `GetMonitorInfoW`
- **URI Launch**: `ShellExecuteW` (`roblox-player:` / `roblox://` schemes only)

## Local Verification

```bash
# Enforce Win32 API allowlist
bash scripts/audit-win32-allowlist.sh

# Run workspace checks & tests
cargo check -q --workspace
cargo test -q --workspace
cargo clippy -q --workspace --all-targets -- -D warnings

# Cross-check Windows MSVC target from Linux
cargo xwin check -q --workspace --target x86_64-pc-windows-msvc
```

## Security & Privacy

Never commit `.ROBLOSECURITY` cookies, authentication tickets, vault files, passwords, or VirusTotal API keys. All automated tests use mocked HTTP fixtures.

## License

Licensed under the [GNU General Public License v3.0 or later](LICENSE) (`GPL-3.0-or-later`).
