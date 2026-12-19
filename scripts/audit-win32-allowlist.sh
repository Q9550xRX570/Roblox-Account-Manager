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

if [ "$FAILED" -ne 0 ]; then
  echo "Win32 allowlist audit FAILED." >&2
  exit 1
fi

echo "Win32 allowlist audit passed."
