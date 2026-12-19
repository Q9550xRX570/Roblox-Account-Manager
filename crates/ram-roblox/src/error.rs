//! Redacted error types for `ram-roblox`.
//!
//! No variant in [`RobloxError`] retains `.ROBLOSECURITY` cookies, auth tickets,
//! launch URIs, HTTP headers, request URLs, or raw response bodies.

use thiserror::Error;

/// Error returned by [`crate::RobloxClient`] and launch URI helpers.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RobloxError {
    /// The supplied `.ROBLOSECURITY` cookie was empty or contained invalid header characters.
    #[error("invalid or empty .ROBLOSECURITY cookie")]
    InvalidCookie,

    /// Roblox rejected the request with HTTP 401 (expired or invalid cookie).
    #[error("authentication failed (HTTP 401)")]
    Unauthorized,

    /// Roblox rejected the request with HTTP 403 and did not supply a usable CSRF token.
    #[error("request forbidden (HTTP 403)")]
    Forbidden,

    /// Roblox still returned HTTP 403 after a single retry with `x-csrf-token`.
    #[error("CSRF token rejected after retry (HTTP 403)")]
    CsrfRejected,

    /// The authentication-ticket response lacked a valid `rbx-authentication-ticket` header.
    #[error("missing or malformed auth ticket in response")]
    MissingAuthTicket,

    /// Roblox rate-limited the request (HTTP 429) beyond the configured retry budget.
    #[error("rate limited by Roblox API (retry after {retry_after_ms}ms)")]
    RateLimited { retry_after_ms: u64 },

    /// Roblox returned an unexpected non-success HTTP status code (body intentionally discarded).
    #[error("unexpected HTTP status {status}")]
    HttpStatus { status: u16 },

    /// A transport-level HTTP failure occurred (URL and body intentionally discarded).
    #[error("network error ({kind})")]
    Network { kind: &'static str },

    /// Response JSON did not match the expected schema (input snippet intentionally discarded).
    #[error("malformed response payload ({kind} at line {line}, column {column})")]
    MalformedPayload {
        kind: &'static str,
        line: usize,
        column: usize,
    },

    /// A private/VIP server URL failed validation.
    #[error("invalid private server link: {0}")]
    InvalidPrivateServerLink(&'static str),

    /// Client configuration contained invalid settings or disallowed insecure URLs.
    #[error("invalid client configuration: {0}")]
    InvalidConfig(&'static str),
}

impl RobloxError {
    /// Convert a `reqwest::Error` without retaining URLs, headers, or message text.
    pub(crate) fn from_reqwest(err: &reqwest::Error) -> Self {
        let kind = if err.is_timeout() {
            "timeout"
        } else if err.is_connect() {
            "connect"
        } else if err.is_redirect() {
            "redirect"
        } else if err.is_decode() {
            "decode"
        } else if err.is_builder() {
            "builder"
        } else if err.is_request() {
            "request"
        } else if err.is_body() {
            "body"
        } else {
            "unknown"
        };
        Self::Network { kind }
    }

    /// Convert a `serde_json::Error` without retaining message text that could echo payloads.
    pub(crate) fn from_serde(err: &serde_json::Error) -> Self {
        let kind = match err.classify() {
            serde_json::error::Category::Io => "io",
            serde_json::error::Category::Syntax => "syntax",
            serde_json::error::Category::Data => "data",
            serde_json::error::Category::Eof => "eof",
        };
        Self::MalformedPayload {
            kind,
            line: err.line(),
            column: err.column(),
        }
    }
}
