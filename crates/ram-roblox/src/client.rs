//! Async pure-Rust Roblox HTTP API client (`reqwest` + `rustls-tls`).
//!
//! Security guarantees:
//! - No shared cookie store across accounts; `Cookie: .ROBLOSECURITY=...` is attached per request.
//! - Sensitive headers are marked sensitive and temporary cookie header buffers are zeroized.
//! - Redirects are disabled so credentials are never forwarded to another origin.
//! - `x-csrf-token` retry happens strictly once per POST request and is never cached globally.
//! - HTTP 429 responses honor `Retry-After` (clamped) with bounded exponential backoff.
//! - Error response bodies are never read or attached to [`RobloxError`].

use std::fmt;
use std::time::Duration;

use ram_core::SecretString;
use reqwest::header::{COOKIE, HeaderValue, ORIGIN, REFERER, RETRY_AFTER};
use reqwest::{Method, Response, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;
use zeroize::Zeroizing;

use crate::RobloxError;
use crate::models::{
    AuthenticatedUser, AvatarHeadshot, ClientConfig, HeadshotSize, PlaceDetails, PlaceDetailsDto,
    PresenceRequest, PresenceResponseDto, PublicServer, PublicServersResponseDto,
    ThumbnailResponseDto, UserPresence,
};

const ROBLOX_REFERER: &str = "https://www.roblox.com/";
const ROBLOX_ORIGIN: &str = "https://www.roblox.com";
const CSRF_HEADER: &str = "x-csrf-token";
const AUTH_TICKET_HEADER: &str = "rbx-authentication-ticket";

const MAX_PRESENCE_BATCH: usize = 50;
const MAX_THUMBNAIL_BATCH: usize = 100;
const MAX_PLACE_DETAILS_BATCH: usize = 100;
const MAX_CSRF_LEN: usize = 256;

/// Stateless async HTTP client for Roblox web APIs.
///
/// Cloning is cheap (`reqwest::Client` uses internal connection pooling) and safe across
/// accounts because no cookie store or CSRF cache is kept on the client.
#[derive(Clone)]
pub struct RobloxClient {
    http: reqwest::Client,
    config: ClientConfig,
}

impl fmt::Debug for RobloxClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RobloxClient")
            .field("endpoints", &self.config.endpoints)
            .field("timeout", &self.config.timeout)
            .field(
                "max_rate_limit_retries",
                &self.config.max_rate_limit_retries,
            )
            .field("allow_loopback_http", &self.config.allow_loopback_http)
            .finish()
    }
}

impl RobloxClient {
    /// Construct a production client targeting official `https://*.roblox.com` APIs.
    pub fn new() -> Result<Self, RobloxError> {
        Self::with_config(ClientConfig::default())
    }

    /// Construct a client with explicit configuration (e.g. offline `wiremock` endpoints).
    pub fn with_config(config: ClientConfig) -> Result<Self, RobloxError> {
        validate_endpoints(&config)?;

        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .https_only(!config.allow_loopback_http)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(config.connect_timeout)
            .timeout(config.timeout)
            .user_agent(config.user_agent.clone())
            .build()
            .map_err(|err| RobloxError::from_reqwest(&err))?;

        Ok(Self { http, config })
    }

    /// Validate a `.ROBLOSECURITY` cookie and retrieve the authenticated account identity.
    ///
    /// Endpoint: `GET /v1/users/authenticated`
    pub async fn get_authenticated_user(
        &self,
        cookie: &SecretString,
    ) -> Result<AuthenticatedUser, RobloxError> {
        let cookie_header = build_cookie_header(cookie)?;
        let url = format!(
            "{}/v1/users/authenticated",
            self.config.endpoints.users_base
        );

        let response = self
            .send_with_retry(Method::GET, |_| {
                Ok(self.http.get(&url).header(COOKIE, cookie_header.clone()))
            })
            .await?;

        decode_json(response).await
    }

    /// Exchange a `.ROBLOSECURITY` cookie for a short-lived Roblox authentication ticket.
    ///
    /// Endpoint: `POST /v1/authentication-ticket`
    /// Automatically acquires `x-csrf-token` on HTTP 403 and retries **once**.
    /// The returned ticket is wrapped in [`SecretString`] and must be zeroized after URI build.
    pub async fn fetch_auth_ticket(
        &self,
        cookie: &SecretString,
    ) -> Result<SecretString, RobloxError> {
        let cookie_header = build_cookie_header(cookie)?;
        let url = format!(
            "{}/v1/authentication-ticket",
            self.config.endpoints.auth_base
        );

        let response = self
            .send_with_retry(Method::POST, |csrf| {
                let mut req = self
                    .http
                    .post(&url)
                    .header(COOKIE, cookie_header.clone())
                    .header(REFERER, ROBLOX_REFERER)
                    .header(ORIGIN, ROBLOX_ORIGIN)
                    .json(&serde_json::json!({}));
                if let Some(token) = csrf {
                    req = req.header(CSRF_HEADER, token);
                }
                Ok(req)
            })
            .await?;

        let raw_ticket = response
            .headers()
            .get(AUTH_TICKET_HEADER)
            .ok_or(RobloxError::MissingAuthTicket)?
            .to_str()
            .map_err(|_| RobloxError::MissingAuthTicket)?;

        let trimmed = raw_ticket.trim();
        if trimmed.is_empty() || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f) {
            return Err(RobloxError::MissingAuthTicket);
        }

        Ok(SecretString::new(trimmed.to_owned()))
    }

    /// Look up presence state for one or more user IDs (chunked in batches of 50).
    ///
    /// Endpoint: `POST /v1/presence/users`
    pub async fn get_presences(
        &self,
        cookie: &SecretString,
        user_ids: &[u64],
    ) -> Result<Vec<UserPresence>, RobloxError> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }

        let cookie_header = build_cookie_header(cookie)?;
        let url = format!("{}/v1/presence/users", self.config.endpoints.presence_base);

        let mut results = Vec::with_capacity(user_ids.len());
        for chunk in user_ids.chunks(MAX_PRESENCE_BATCH) {
            let body = PresenceRequest { user_ids: chunk };
            let response = self
                .send_with_retry(Method::POST, |csrf| {
                    let mut req = self
                        .http
                        .post(&url)
                        .header(COOKIE, cookie_header.clone())
                        .header(REFERER, ROBLOX_REFERER)
                        .header(ORIGIN, ROBLOX_ORIGIN)
                        .json(&body);
                    if let Some(token) = csrf {
                        req = req.header(CSRF_HEADER, token);
                    }
                    Ok(req)
                })
                .await?;

            let parsed: PresenceResponseDto = decode_json(response).await?;
            results.extend(parsed.user_presences.into_iter().map(UserPresence::from));
        }

        Ok(results)
    }

    /// Fetch avatar headshot thumbnail metadata for one or more user IDs (chunked by 100).
    ///
    /// Endpoint: `GET /v1/users/avatar-headshot`
    pub async fn get_headshot_thumbnails(
        &self,
        user_ids: &[u64],
        size: HeadshotSize,
    ) -> Result<Vec<AvatarHeadshot>, RobloxError> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }

        let url = format!(
            "{}/v1/users/avatar-headshot",
            self.config.endpoints.thumbnails_base
        );
        let size_str = size.as_api_str();

        let mut results = Vec::with_capacity(user_ids.len());
        for chunk in user_ids.chunks(MAX_THUMBNAIL_BATCH) {
            let ids_param = chunk
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",");

            let response = self
                .send_with_retry(Method::GET, |_| {
                    Ok(self.http.get(&url).query(&[
                        ("userIds", ids_param.as_str()),
                        ("size", size_str),
                        ("format", "Png"),
                        ("isCircular", "false"),
                    ]))
                })
                .await?;

            let parsed: ThumbnailResponseDto = decode_json(response).await?;
            results.extend(parsed.data.into_iter().map(AvatarHeadshot::from));
        }

        Ok(results)
    }

    /// Fetch game/place metadata for one or more place IDs (chunked by 100).
    ///
    /// Endpoint: `GET /v1/games/multiget-place-details`
    pub async fn get_place_details(
        &self,
        cookie: &SecretString,
        place_ids: &[u64],
    ) -> Result<Vec<PlaceDetails>, RobloxError> {
        if place_ids.is_empty() {
            return Ok(Vec::new());
        }

        let cookie_header = build_cookie_header(cookie)?;
        let url = format!(
            "{}/v1/games/multiget-place-details",
            self.config.endpoints.games_base
        );

        let mut results = Vec::with_capacity(place_ids.len());
        for chunk in place_ids.chunks(MAX_PLACE_DETAILS_BATCH) {
            let id_strings: Vec<String> = chunk.iter().map(u64::to_string).collect();
            let query_pairs: Vec<(&str, &str)> = id_strings
                .iter()
                .map(|id| ("placeIds", id.as_str()))
                .collect();

            let response = self
                .send_with_retry(Method::GET, |_| {
                    Ok(self
                        .http
                        .get(&url)
                        .header(COOKIE, cookie_header.clone())
                        .query(&query_pairs))
                })
                .await?;

            let parsed: Vec<PlaceDetailsDto> = decode_json(response).await?;
            results.extend(parsed.into_iter().map(PlaceDetails::from));
        }

        Ok(results)
    }

    /// Find the lowest-population non-full public server for `place_id`.
    ///
    /// Endpoint: `GET /v1/games/{placeId}/servers/Public?sortOrder=Asc&excludeFullGames=true&limit=10`
    pub async fn find_small_public_server(
        &self,
        place_id: u64,
    ) -> Result<Option<PublicServer>, RobloxError> {
        let url = format!(
            "{}/v1/games/{place_id}/servers/Public",
            self.config.endpoints.games_base
        );
        let response = self
            .send_with_retry(Method::GET, |_| {
                Ok(self.http.get(&url).query(&[
                    ("sortOrder", "Asc"),
                    ("excludeFullGames", "true"),
                    ("limit", "10"),
                ]))
            })
            .await?;

        let parsed: PublicServersResponseDto = decode_json(response).await?;
        let best = parsed
            .data
            .into_iter()
            .filter(|s| !s.id.trim().is_empty() && s.playing < s.max_players)
            .min_by_key(|s| s.playing)
            .map(PublicServer::from);
        Ok(best)
    }

    async fn send_with_retry<F>(
        &self,
        method: Method,
        build_request: F,
    ) -> Result<Response, RobloxError>
    where
        F: Fn(Option<&str>) -> Result<reqwest::RequestBuilder, RobloxError>,
    {
        let mut csrf_token: Option<Zeroizing<String>> = None;
        let mut csrf_retried = false;
        let mut rate_limit_retries = 0usize;

        loop {
            let req = build_request(csrf_token.as_deref().map(String::as_str))?;
            let response = req
                .send()
                .await
                .map_err(|e| RobloxError::from_reqwest(&e))?;
            let status = response.status();

            if status.is_success() {
                return Ok(response);
            }

            if status == StatusCode::UNAUTHORIZED {
                return Err(RobloxError::Unauthorized);
            }

            if status == StatusCode::FORBIDDEN {
                if method == Method::POST && !csrf_retried {
                    if let Some(token) = extract_csrf_token(&response) {
                        csrf_token = Some(token);
                        csrf_retried = true;
                        continue;
                    }
                    return Err(RobloxError::Forbidden);
                }
                return if csrf_retried {
                    Err(RobloxError::CsrfRejected)
                } else {
                    Err(RobloxError::Forbidden)
                };
            }

            if status == StatusCode::TOO_MANY_REQUESTS {
                let delay = compute_retry_delay(&response, rate_limit_retries, &self.config);
                if rate_limit_retries >= self.config.max_rate_limit_retries {
                    let retry_after_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
                    return Err(RobloxError::RateLimited { retry_after_ms });
                }
                tokio::time::sleep(delay).await;
                rate_limit_retries += 1;
                continue;
            }

            return Err(RobloxError::HttpStatus {
                status: status.as_u16(),
            });
        }
    }
}

fn validate_endpoints(config: &ClientConfig) -> Result<(), RobloxError> {
    if config.base_backoff > config.max_backoff {
        return Err(RobloxError::InvalidConfig(
            "base_backoff must not exceed max_backoff",
        ));
    }

    for raw in config.endpoints.iter() {
        let parsed = Url::parse(raw)
            .map_err(|_| RobloxError::InvalidConfig("endpoint must be a valid URL"))?;
        match parsed.scheme() {
            "https" => {}
            "http" if config.allow_loopback_http => {
                if !is_loopback_host(parsed.host_str()) {
                    return Err(RobloxError::InvalidConfig(
                        "plain http endpoints are restricted to loopback hosts",
                    ));
                }
            }
            _ => {
                return Err(RobloxError::InvalidConfig("endpoint must use https"));
            }
        }
    }

    Ok(())
}

fn is_loopback_host(host: Option<&str>) -> bool {
    matches!(host, Some("127.0.0.1" | "localhost" | "[::1]"))
}

fn build_cookie_header(cookie: &SecretString) -> Result<HeaderValue, RobloxError> {
    let raw = cookie.expose_secret().trim();
    if raw.is_empty() || raw.bytes().any(|b| b < 0x20 || b == 0x7f || b == b';') {
        return Err(RobloxError::InvalidCookie);
    }

    let mut formatted = Zeroizing::new(String::with_capacity(".ROBLOSECURITY=".len() + raw.len()));
    formatted.push_str(".ROBLOSECURITY=");
    formatted.push_str(raw);

    let mut header = HeaderValue::from_str(&formatted).map_err(|_| RobloxError::InvalidCookie)?;
    header.set_sensitive(true);
    Ok(header)
}

fn extract_csrf_token(response: &Response) -> Option<Zeroizing<String>> {
    let raw = response.headers().get(CSRF_HEADER)?.to_str().ok()?.trim();
    if raw.is_empty() || raw.len() > MAX_CSRF_LEN || raw.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    Some(Zeroizing::new(raw.to_owned()))
}

fn compute_retry_delay(response: &Response, attempt: usize, config: &ClientConfig) -> Duration {
    if let Some(secs) = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        return Duration::from_secs(secs).min(config.max_backoff);
    }

    let factor = 1u32
        .checked_shl(u32::try_from(attempt).unwrap_or(31))
        .unwrap_or(u32::MAX);
    config
        .base_backoff
        .saturating_mul(factor)
        .min(config.max_backoff)
}

async fn decode_json<T: DeserializeOwned>(response: Response) -> Result<T, RobloxError> {
    let bytes = response
        .bytes()
        .await
        .map_err(|e| RobloxError::from_reqwest(&e))?;
    serde_json::from_slice(&bytes).map_err(|e| RobloxError::from_serde(&e))
}
