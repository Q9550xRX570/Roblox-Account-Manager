---
name: ui-theming
description: Design tokens, egui/eframe + glow theming rules, dense account table guidelines, and Drive ui-palette.md sync workflow for crates/ram-app.
---

# UI & Theming Skill (`crates/ram-app`)

Use this skill whenever designing or modifying `crates/ram-app` UI views, theme tokens, status badges, or layout density.

## Rendering Defaults
- Use `eframe` with the `glow` (OpenGL) backend — do not switch to `wgpu` unless explicitly requested.
- Avoid bundling large custom fonts in the binary; rely on crisp default `egui` fonts and compact vector/Unicode indicators to keep `.exe`/`.msi` size and AV heuristic surface small.

## Theme Palette Source
Fetch `ui-palette.md` from Google Drive folder `1x-KWXa4vNbhlj68Yw_GcZaKz_j19fgfD` on demand before tweaking colors:
```bash
gdrive readonly search --parent-id 1x-KWXa4vNbhlj68Yw_GcZaKz_j19fgfD --name-exact "ui-palette.md"
```
Supported themes (`ram_core::ThemeId`):
1. `DarkSlate` (default) — low-glare slate surfaces, cool cyan/blue accent, muted borders.
2. `Light` — clean neutral off-white surfaces, high-legibility ink, accessible contrast.
3. `Midnight` — true-dark high-contrast surfaces with crisp borders and vivid status badges.

## Layout & UX Rules
- Use `egui_extras::TableBuilder` for dense, sortable, filterable account rows.
- Never render plaintext `.ROBLOSECURITY` cookies or auth tickets in tables, tooltips, or debug UI; mask cookie inputs and clear buffers after submit.
- Never block the `eframe` render thread with network or disk I/O — dispatch work through channels to a background worker and call `ctx.request_repaint()`.
- Keep view-model/filter/state logic pure so it is unit-testable headlessly on Linux.

## Verification
```bash
cargo test -q -p ram-app
cargo clippy -q -p ram-app -- -D warnings
cargo xwin check -q -p ram-app --target x86_64-pc-windows-msvc
```
