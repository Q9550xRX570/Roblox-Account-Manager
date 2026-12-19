---
name: win32-tiling
description: Strict Win32 API allowlist, DPAPI/mutex/tiling/launcher implementation patterns, cfg(not(windows)) Linux stubs, and audit verification for crates/ram-win32.
---

# Win32 & Tiling Skill (`crates/ram-win32`)

Use this skill whenever editing `crates/ram-win32`, Windows API bindings, DPI/monitor tiling math, or `scripts/audit-win32-allowlist.sh`.

## Strict Win32 API Allowlist
Only the following Win32 functions may be referenced anywhere in the repo (and **only** inside `crates/ram-win32`):
- **DPAPI**: `CryptProtectData`, `CryptUnprotectData`, `LocalFree`
- **Mutex (opt-in)**: `CreateMutexW`, `ReleaseMutex`, `CloseHandle`
- **Window Tiling**: `EnumWindows`, `GetWindowThreadProcessId`, `GetClassNameW`, `GetWindowTextW`, `IsWindowVisible`, `IsIconic`, `ShowWindow`, `SetWindowPos`, `MonitorFromPoint`, `GetMonitorInfoW`
- **URI Launch**: `ShellExecuteW` (must validate `roblox-player:` or `roblox://` prefix before calling)

## Forbidden APIs & Feature Flags
Never call or enable features for:
- `OpenProcess`, `ReadProcessMemory`, `WriteProcessMemory`, `VirtualAlloc*`, `CreateRemoteThread`, `DuplicateHandle`, `NtQuerySystemInformation`, `SetWindowsHookEx*`
- `windows-sys` features `Win32_System_Diagnostics_Debug` or `Win32_System_Memory`

## Structure & Safety Pattern
1. Keep pure layout/geometry calculation (`compute_tile_rects`) in `crates/ram-core` so it is 100% unit-tested on Linux.
2. Wrap every `unsafe` Win32 call in a minimal safe helper with a `// SAFETY:` comment explaining pointer validity, lifetimes, and RAII cleanup (e.g., `LocalFree` drop guard for DPAPI `DATA_BLOB`, `ReleaseMutex` + `CloseHandle` on `MultiInstanceGuard` drop).
3. Always provide `#[cfg(not(windows))]` stubs returning `PlatformError::UnsupportedOnOs` so Linux checks and tests pass.
4. Use `CRYPTPROTECT_UI_FORBIDDEN` for DPAPI calls. Never pass arbitrary URLs or executables to `ShellExecuteW`.
5. Keep DPI-aware monitor work-area rects (`rcWork`, not `rcMonitor`) so taskbar space is respected.

## Verification
```bash
bash scripts/audit-win32-allowlist.sh
cargo test -q -p ram-win32
cargo clippy -q -p ram-win32 -- -D warnings
cargo xwin check -q -p ram-win32 --target x86_64-pc-windows-msvc
```
