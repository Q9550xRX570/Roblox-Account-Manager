//! Zero-secret `tracing` subscriber setup.
//!
//! Security rules:
//! - Never log `.ROBLOSECURITY` cookies, auth tickets, DEKs, KEKs, passwords, or backup passphrases.
//! - Verbose HTTP/TLS crates (`hyper`, `reqwest`, `rustls`, `h2`) default to `warn` to avoid leaking
//!   headers or request metadata even if `RUST_LOG` is partially adjusted.

use tracing_subscriber::EnvFilter;

/// Default `tracing` filter directive string used when `RUST_LOG` is unset.
pub const DEFAULT_LOG_FILTER: &str = "info,ram_app=info,ram_core=info,ram_crypto=info,ram_roblox=info,ram_win32=info,hyper=warn,reqwest=warn,rustls=warn,h2=warn,winit=warn,eframe=warn,egui_glow=warn";

/// Initialize the global `tracing` subscriber idempotently.
///
/// Safe to call multiple times (e.g. from unit tests or app startup); subsequent calls are no-ops.
pub fn init_tracing() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_FILTER));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .with_ansi(false)
        .compact()
        .try_init();
}

/// Defense-in-depth sanitizer for any user-originated text before displaying or logging.
///
/// Strips Roblox cookie prefixes and known warning markers so accidental pastes cannot appear
/// verbatim in status notices or diagnostics.
pub fn redact_cookie_like(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("_|WARNING:-DO-NOT-SHARE-THIS")
        || trimmed.contains(".ROBLOSECURITY=")
        || (trimmed.len() >= 120 && !trimmed.contains(' '))
    {
        return "[REDACTED]".to_owned();
    }
    trimmed.to_owned()
}
