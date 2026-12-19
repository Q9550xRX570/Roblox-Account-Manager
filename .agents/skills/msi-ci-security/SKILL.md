---
name: msi-ci-security
description: WiX .msi packaging rules, Windows Defender MpCmdRun checks, winres metadata, SignPath OSS signing prep, and GitHub Actions security workflow guidance.
---

# MSI, CI & Security Packaging Skill

Use this skill when editing `wix/main.wxs`, `crates/ram-app/build.rs`, or `.github/workflows/{ci,release}.yml`.

## Packaging Rules
1. **No Packers / UPX**: Never run UPX or binary obfuscators/packers — they heavily spike Windows Defender and VirusTotal false positives.
2. **PE Version Metadata**: Always populate Windows `winres` metadata (`FileDescription`, `ProductName`, `CompanyName`, `FileVersion`, icon) on `ram-app.exe`.
3. **Balanced Release Profile**: Prefer `lto = "thin"` and avoid aggressive obfuscation or stripped diagnostics that degrade heuristic trust.
4. **WiX `.msi` (`cargo-wix`)**:
   - No elevated background Windows services or scheduled tasks.
   - Install Start Menu shortcut and support clean uninstall (preserve user vault by default or prompt explicitly).
   - Keep metadata aligned with `GPL-3.0-or-later` for SignPath Foundation OSS signing compatibility.

## Required CI Checks
1. `test "$(wc -l < AGENTS.md)" -lt 60`
2. `bash scripts/audit-win32-allowlist.sh`
3. Native `windows-latest` `cargo test --workspace` (exercises real DPAPI & mutex tests).
4. Windows Defender scan on `windows-latest`:
   ```powershell
   & "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File target\release\ram-app.exe
   ```
5. Emit `SHA256SUMS.txt` alongside `.msi` and portable `.zip`.

## SignPath Prep Checklist
- Reproducible/auditable GitHub Actions build provenance.
- Public repository with OSI-approved license (`GPL-3.0-or-later`).
- Security policy & Win32 allowlist disclosure in `README.md`.
