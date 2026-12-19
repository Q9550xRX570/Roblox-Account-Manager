---
name: roblox-api
description: Patterns and invariants for adding or modifying Roblox HTTP API endpoints, CSRF handling, auth-ticket exchange, launch URI building, and wiremock tests inside crates/ram-roblox.
---

# Roblox API Skill (`crates/ram-roblox`)

Use this skill whenever adding, updating, or debugging Roblox HTTP endpoints or URI launch builders.

## Hard Rules
1. **TLS**: Use `reqwest` with `default-features = false` and `rustls-tls`. Never enable `native-tls` or OpenSSL.
2. **Secret Hygiene**: Accept `.ROBLOSECURITY` cookies and return auth tickets/launch URIs strictly inside `ram_core::SecretString`. Never log headers, request URLs containing tickets, or raw error bodies that could echo credentials.
3. **Cookie Isolation**: Never share a global `reqwest::Client` cookie store across accounts. Attach the `Cookie: .ROBLOSECURITY=...` header explicitly per request.
4. **Offline Tests Only**: Never hit live Roblox endpoints or commit real cookies. Use `wiremock` with synthetic placeholder values (e.g., `_|WARNING:-TEST-FAKE-COOKIE|_`).

## Endpoint Checklist
- Validate/authenticate: `GET https://users.roblox.com/v1/users/authenticated`
- CSRF token & single retry: On `403`, read `x-csrf-token` response header; retry the exact POST request **once** with that header.
- Auth ticket exchange: `POST https://auth.roblox.com/v1/authentication-ticket` with `Referer: https://www.roblox.com/` and `x-csrf-token`; read `rbx-authentication-ticket` response header into `SecretString` and zeroize once launch URI is built.
- Presence batch lookup: `POST https://presence.roblox.com/v1/presence/users`
- Headshot thumbnails: `GET https://thumbnails.roblox.com/v1/users/avatar-headshot`
- Place/game metadata: `GET https://games.roblox.com/v1/games/multiget-place-details`
- Rate limits: Respect `429` and `Retry-After` with bounded exponential backoff.

## Launch URI Format
Build strictly with `roblox-player:1+launchmode:play+gameinfo:<ticket>+launchtime:<ms>+placelauncherurl:<encoded>+browsertrackerid:<id>`. Return as `SecretString`. Reject invalid/non-Roblox hosts when parsing private server links.

## Verification
```bash
cargo test -q -p ram-roblox
cargo clippy -q -p ram-roblox -- -D warnings
cargo xwin check -q -p ram-roblox --target x86_64-pc-windows-msvc
```
