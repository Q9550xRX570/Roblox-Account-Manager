---
name: vt-tracking
description: Opt-in VirusTotal v3 API scan workflow and Google Drive vt-tracking.csv logging format for tagged release artifacts.
---

# VirusTotal Tracking Skill

Use this skill when running release AV verification or updating `vt-tracking.csv` in Google Drive.

## Secret Hygiene
- `VT_API_KEY` must live **exclusively** in GitHub Actions Secrets (`secrets.VT_API_KEY`).
- Never print, log, echo, commit, or write `VT_API_KEY` to any file, artifact, or Drive sheet.
- Make VT submission strictly opt-in: skip cleanly when `secrets.VT_API_KEY` is unset.

## Workflow (Tagged Releases / `workflow_dispatch`)
1. Compute SHA-256 of the built `.exe` and `.msi`.
2. If `VT_API_KEY` is set:
   - Upload artifact to `POST https://www.virustotal.com/api/v3/files` with header `x-apikey: $VT_API_KEY` (never echo the header).
   - Poll `GET https://www.virustotal.com/api/v3/analyses/{id}` (bounded retries) to collect `malicious`, `suspicious`, and total engine count.
   - Build permalink `https://www.virustotal.com/gui/file/{sha256}`.
3. Record one CSV row matching Drive `vt-tracking.csv` schema:
   ```text
   version,date_utc,artifact,sha256,mpcmdrun_result,vt_detections,vt_total,vt_permalink,notes
   ```
4. Update `vt-tracking.csv` in Drive folder `1x-KWXa4vNbhlj68Yw_GcZaKz_j19fgfD` via `gdrive mutate update` after downloading the current copy and appending the new row.

## False-Positive Triage
- Check `scripts/audit-win32-allowlist.sh` first to ensure no suspicious APIs slipped in.
- Verify no UPX/packing was applied and PE version metadata (`winres`) is intact.
- Document vendor name and submission date in the `notes` column when filing a false-positive report.
