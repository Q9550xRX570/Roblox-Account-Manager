# Roblox Account Manager — Agent Invariants

Clean-room Rust (`egui`/`eframe` + `glow`) Windows Roblox Account Manager.
5 crates: `ram-core`, `ram-crypto`, `ram-roblox`, `ram-win32`, `ram-app`.

## Non-Negotiable Rules
1. **Pure-Rust Crypto & TLS**: Use only `chacha20poly1305`, `argon2`, `zeroize`, `rand_core`/`getrandom`, and `reqwest` with `rustls-tls`. No OpenSSL or C crypto libs.
2. **Strict Win32 API Allowlist** (`crates/ram-win32` only):
   - DPAPI: `CryptProtectData`, `CryptUnprotectData`, `LocalFree`
   - Mutex (opt-in): `CreateMutexW`, `ReleaseMutex`, `CloseHandle`
   - Tiling: `EnumWindows`, `GetWindowThreadProcessId`, `GetClassNameW`, `GetWindowTextW`, `IsWindowVisible`, `IsIconic`, `ShowWindow`, `SetWindowPos`, `MonitorFromPoint`, `GetMonitorInfoW`
   - Launch: `ShellExecuteW` (`roblox-player:` / `roblox://` only)
   - Forbidden everywhere: `OpenProcess`, `ReadProcessMemory`, `WriteProcessMemory`, `VirtualAlloc*`, `CreateRemoteThread`, `DuplicateHandle`, `NtQuerySystemInformation`, `SetWindowsHookEx*`.
3. **Zero Secret Logging**: Never log, print, panic-format, or commit `.ROBLOSECURITY` cookies, auth tickets, DEKs, KEKs, passwords, or `VT_API_KEY`. Wrap secrets in redacted newtypes (`SecretString`).
4. **No Botting / Injection**: Never add automation, macros, memory patching, or anti-cheat bypass code.
5. **Quiet Crate-Scoped Cargo** (mandatory to avoid flooding context):
   - Check Linux: `cargo check -q -p <crate>`
   - Test Linux: `cargo test -q -p <crate>`
   - Cross-check Windows: `cargo xwin check -q -p <crate> --target x86_64-pc-windows-msvc`
   - Lint: `cargo clippy -q -p <crate> -- -D warnings`
   - Full workspace only at milestone end or CI.
6. **Progressive Skills**: Load `.agents/skills/<name>/SKILL.md` only when working in that area:
   - `roblox-api`, `win32-tiling`, `ui-theming`, `msi-ci-security`, `vt-tracking`
7. **On-Demand Drive Refs** (folder `1x-KWXa4vNbhlj68Yw_GcZaKz_j19fgfD`):
   - Fetch only when needed via `gdrive readonly search/download`: `PRD.md`, `vt-tracking.csv`, `ui-palette.md`.
   - Never dump large images or full docs into the repo or chat.
8. **Session Hygiene**: One milestone per fresh conversation; use `/compact` between sub-tasks. Do not use `/swarm` unless explicitly requested.
