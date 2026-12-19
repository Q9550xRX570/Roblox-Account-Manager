#!/usr/bin/env bash
set -euo pipefail

# Strict Win32 API allowlist & pure-Rust hygiene audit.
# Fails CI if any forbidden Win32 symbol, feature flag, or unexpected unsafe/TLS dependency appears.

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

FAILED=0

FORBIDDEN_SYMBOLS=(
  'OpenProcess'
  'ReadProcessMemory'
  'WriteProcessMemory'
  'VirtualAlloc'
  'VirtualAllocEx'
  'VirtualProtect'
  'VirtualProtectEx'
  'CreateRemoteThread'
  'DuplicateHandle'
  'NtQuerySystemInformation'
  'NtOpenProcess'
  'NtReadVirtualMemory'
  'NtWriteVirtualMemory'
  'SetWindowsHookEx'
  'SetWindowsHookExA'
  'SetWindowsHookExW'
  'QueueUserAPC'
  'SetThreadContext'
  'GetThreadContext'
  'SuspendThread'
)

FORBIDDEN_FEATURES=(
  'Win32_System_Diagnostics_Debug'
  'Win32_System_Memory'
)

FORBIDDEN_DEPS=(
  'openssl'
  'native-tls'
)

PATTERN="$(IFS='|'; echo "${FORBIDDEN_SYMBOLS[*]}")"

# 1. Check Rust sources under crates/ for forbidden Win32 symbols.
if rg -n --glob '*.rs' -e "\\b(${PATTERN})\\b" crates/ | grep -vE ':[0-9]+:[[:space:]]*//' > /tmp/ram_audit_syms.txt; then
  echo "ERROR: Forbidden Win32 symbol(s) detected in crates/:" >&2
  cat /tmp/ram_audit_syms.txt >&2
  FAILED=1
fi
rm -f /tmp/ram_audit_syms.txt

# 2. Check Cargo.toml files for forbidden Windows feature flags.
FEAT_PATTERN="$(IFS='|'; echo "${FORBIDDEN_FEATURES[*]}")"
if rg -n --glob 'Cargo.toml' -e "(${FEAT_PATTERN})" . > /tmp/ram_audit_feats.txt; then
  echo "ERROR: Forbidden Win32 feature flag(s) detected in Cargo.toml:" >&2
  cat /tmp/ram_audit_feats.txt >&2
  FAILED=1
fi
rm -f /tmp/ram_audit_feats.txt

# 3. Check Cargo.toml files for forbidden OpenSSL / native-tls dependencies.
DEP_PATTERN="$(IFS='|'; echo "${FORBIDDEN_DEPS[*]}")"
if rg -n --glob 'Cargo.toml' -e "(${DEP_PATTERN})" Cargo.toml crates/ > /tmp/ram_audit_deps.txt; then
  echo "ERROR: Forbidden non-rustls TLS/crypto dependency detected:" >&2
  cat /tmp/ram_audit_deps.txt >&2
  FAILED=1
fi
rm -f /tmp/ram_audit_deps.txt

# 4. Ensure windows-sys / windows dependencies appear only inside crates/ram-win32/Cargo.toml.
if rg -n --glob 'Cargo.toml' --glob '!crates/ram-win32/Cargo.toml' -e '^[[:space:]]*(windows-sys|windows)[[:space:]]*=' crates/ > /tmp/ram_audit_win_crate.txt; then
  echo "ERROR: Windows bindings must only be declared in crates/ram-win32/Cargo.toml:" >&2
  cat /tmp/ram_audit_win_crate.txt >&2
  FAILED=1
fi
rm -f /tmp/ram_audit_win_crate.txt

# 5. Ensure unsafe blocks/functions only appear inside crates/ram-win32/.
if rg -n --glob '*.rs' --glob '!crates/ram-win32/**' -e '\bunsafe\b[[:space:]]*(\{|fn\b|impl\b|trait\b|extern\b)' crates/ | grep -vE ':[0-9]+:[[:space:]]*//' > /tmp/ram_audit_unsafe.txt; then
  echo "ERROR: unsafe code is forbidden outside crates/ram-win32/:" >&2
  cat /tmp/ram_audit_unsafe.txt >&2
  FAILED=1
fi
rm -f /tmp/ram_audit_unsafe.txt

# 6. Ensure unsafe_code = "allow" appears only in crates/ram-win32/Cargo.toml.
if rg -n --glob 'Cargo.toml' --glob '!crates/ram-win32/Cargo.toml' -e 'unsafe_code[[:space:]]*=[[:space:]]*"allow"' Cargo.toml crates/ > /tmp/ram_audit_unsafe_lint.txt; then
  echo "ERROR: unsafe_code = \"allow\" is only permitted in crates/ram-win32/Cargo.toml:" >&2
  cat /tmp/ram_audit_unsafe_lint.txt >&2
  FAILED=1
fi
rm -f /tmp/ram_audit_unsafe_lint.txt

# 7. Enforce the exact windows-sys feature allowlist in crates/ram-win32/Cargo.toml.
if ! python3 - <<'PY'
import sys
import tomllib

ALLOWED_FEATURES = {
    "Win32_Foundation",
    "Win32_Graphics_Gdi",
    "Win32_Security_Cryptography",
    "Win32_System_Threading",
    "Win32_UI_Shell",
    "Win32_UI_WindowsAndMessaging",
}

with open("crates/ram-win32/Cargo.toml", "rb") as f:
    manifest = tomllib.load(f)

errors = []

for section_name in ("dependencies", "dev-dependencies", "build-dependencies"):
    section = manifest.get(section_name, {})
    for bad_dep in ("windows", "windows-sys"):
        if bad_dep in section:
            errors.append(
                f"{bad_dep} must be declared only under [target.'cfg(windows)'.dependencies], not [{section_name}]"
            )

win_target = manifest.get("target", {}).get("cfg(windows)", {})
for section_name in ("dependencies", "dev-dependencies", "build-dependencies"):
    section = win_target.get(section_name, {})
    if "windows" in section:
        errors.append(f"Use windows-sys instead of windows in [target.'cfg(windows)'.{section_name}]")
    if section_name != "dependencies" and "windows-sys" in section:
        errors.append(f"windows-sys is only allowed in [target.'cfg(windows)'.dependencies], not {section_name}")

win_sys = win_target.get("dependencies", {}).get("windows-sys")
if not isinstance(win_sys, dict):
    errors.append("Expected table declaration for windows-sys under [target.'cfg(windows)'.dependencies]")
else:
    if win_sys.get("default-features") is True:
        errors.append("windows-sys must not explicitly enable default-features = true")
    features = set(win_sys.get("features", []))
    disallowed = sorted(features - ALLOWED_FEATURES)
    if disallowed:
        errors.append(f"Disallowed windows-sys feature(s): {', '.join(disallowed)}")
    if not features:
        errors.append("windows-sys feature list is unexpectedly empty")

if errors:
    for err in errors:
        print(f"ERROR: {err}", file=sys.stderr)
    sys.exit(1)
PY
then
  FAILED=1
fi

if [ "$FAILED" -ne 0 ]; then
  echo "Win32 allowlist audit FAILED." >&2
  exit 1
fi

echo "Win32 allowlist audit passed."
