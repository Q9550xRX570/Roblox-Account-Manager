//! Roblox launch URI builder and private/VIP server link parser.

use std::time::{SystemTime, UNIX_EPOCH};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use ram_core::{LaunchTarget, SecretString};
use url::Url;
use zeroize::Zeroizing;

use crate::RobloxError;

const PLACE_LAUNCHER_BASE: &str = "https://assetgame.roblox.com/game/PlaceLauncher.ashx";
const ALLOWED_ROBLOX_HOSTS: &[&str] = &["www.roblox.com", "roblox.com", "web.roblox.com"];

/// RFC 3986 unreserved characters remain literal; everything else is percent-encoded.
const QUERY_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// Build a `roblox-player:` launch URI wrapped in [`SecretString`].
///
/// The returned URI contains the authentication ticket and must never be logged or
/// written to disk. Callers should drop it immediately after passing it to the OS launcher.
pub fn build_launch_uri(
    target: &LaunchTarget,
    auth_ticket: &SecretString,
    browser_tracker_id: u64,
) -> SecretString {
    let launch_time_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    build_launch_uri_at(target, auth_ticket, browser_tracker_id, launch_time_ms)
}

/// Deterministic variant of [`build_launch_uri`] accepting an explicit launch timestamp (ms).
pub fn build_launch_uri_at(
    target: &LaunchTarget,
    auth_ticket: &SecretString,
    browser_tracker_id: u64,
    launch_time_ms: u64,
) -> SecretString {
    let place_launcher_url = build_place_launcher_url(target, browser_tracker_id);
    let encoded_launcher = utf8_percent_encode(&place_launcher_url, QUERY_ENCODE_SET);

    let mut uri = Zeroizing::new(String::with_capacity(
        128 + auth_ticket.len() + place_launcher_url.len() * 2,
    ));
    uri.push_str("roblox-player:1+launchmode:play+gameinfo:");
    uri.push_str(auth_ticket.expose_secret());
    uri.push_str("+launchtime:");
    uri.push_str(&launch_time_ms.to_string());
    uri.push_str("+placelauncherurl:");
    for chunk in encoded_launcher {
        uri.push_str(chunk);
    }
    uri.push_str("+browsertrackerid:");
    uri.push_str(&browser_tracker_id.to_string());

    // Move out of Zeroizing without cloning the buffer containing the auth ticket.
    let owned = std::mem::take(&mut *uri);
    SecretString::new(owned)
}

fn build_place_launcher_url(target: &LaunchTarget, browser_tracker_id: u64) -> String {
    match target {
        LaunchTarget::PlaceId { place_id } => format!(
            "{PLACE_LAUNCHER_BASE}?request=RequestGame&browserTrackerId={browser_tracker_id}&placeId={place_id}&isPlayTogetherGame=false"
        ),
        LaunchTarget::PlaceJob { place_id, job_id } => {
            let encoded_job = utf8_percent_encode(job_id, QUERY_ENCODE_SET);
            format!(
                "{PLACE_LAUNCHER_BASE}?request=RequestGameJob&browserTrackerId={browser_tracker_id}&placeId={place_id}&gameId={encoded_job}&isPlayTogetherGame=false"
            )
        }
        LaunchTarget::PrivateServerLink {
            place_id,
            link_code,
            access_code,
        } => {
            let encoded_link = utf8_percent_encode(link_code, QUERY_ENCODE_SET);
            if let Some(access) = access_code.as_deref().filter(|s| !s.is_empty()) {
                let encoded_access = utf8_percent_encode(access, QUERY_ENCODE_SET);
                format!(
                    "{PLACE_LAUNCHER_BASE}?request=RequestPrivateGame&browserTrackerId={browser_tracker_id}&placeId={place_id}&accessCode={encoded_access}&linkCode={encoded_link}"
                )
            } else {
                format!(
                    "{PLACE_LAUNCHER_BASE}?request=RequestPrivateGame&browserTrackerId={browser_tracker_id}&placeId={place_id}&linkCode={encoded_link}"
                )
            }
        }
    }
}

/// Parse and strictly validate an official Roblox private/VIP server link.
///
/// Accepts URLs of the form:
/// `https://www.roblox.com/games/<place_id>[/<slug>]?privateServerLinkCode=<code>`
/// (also allowing `roblox.com` and `web.roblox.com`).
///
/// Rejects non-HTTPS schemes, non-Roblox hosts, embedded userinfo, non-default ports,
/// invalid place IDs, and missing/malformed link codes.
pub fn parse_private_server_link(input: &str) -> Result<LaunchTarget, RobloxError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(RobloxError::InvalidPrivateServerLink("empty link"));
    }

    let parsed =
        Url::parse(trimmed).map_err(|_| RobloxError::InvalidPrivateServerLink("malformed URL"))?;

    if parsed.scheme() != "https" {
        return Err(RobloxError::InvalidPrivateServerLink(
            "only https links are allowed",
        ));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(RobloxError::InvalidPrivateServerLink(
            "userinfo is not allowed in URL",
        ));
    }

    if parsed.port().is_some() {
        return Err(RobloxError::InvalidPrivateServerLink(
            "custom ports are not allowed",
        ));
    }

    let host = parsed
        .host_str()
        .ok_or(RobloxError::InvalidPrivateServerLink("missing host"))?;
    let host_lower = host.to_ascii_lowercase();
    if !ALLOWED_ROBLOX_HOSTS.contains(&host_lower.as_str()) {
        return Err(RobloxError::InvalidPrivateServerLink("non-Roblox host"));
    }

    let mut segments = parsed
        .path_segments()
        .ok_or(RobloxError::InvalidPrivateServerLink("missing path"))?;
    if segments.next() != Some("games") {
        return Err(RobloxError::InvalidPrivateServerLink(
            "path must start with /games/<place_id>",
        ));
    }

    let place_id_str = segments
        .next()
        .ok_or(RobloxError::InvalidPrivateServerLink("missing place id"))?;
    if place_id_str.is_empty() || !place_id_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(RobloxError::InvalidPrivateServerLink("invalid place id"));
    }
    let place_id = place_id_str
        .parse::<u64>()
        .ok()
        .filter(|&id| id > 0)
        .ok_or(RobloxError::InvalidPrivateServerLink("invalid place id"))?;

    let mut link_code: Option<String> = None;
    let mut access_code: Option<String> = None;

    for (key, value) in parsed.query_pairs() {
        if key == "privateServerLinkCode" {
            if !is_valid_link_param(&value) {
                return Err(RobloxError::InvalidPrivateServerLink(
                    "invalid privateServerLinkCode",
                ));
            }
            link_code = Some(value.into_owned());
        } else if key == "accessCode" && !value.is_empty() {
            if !is_valid_link_param(&value) {
                return Err(RobloxError::InvalidPrivateServerLink("invalid accessCode"));
            }
            access_code = Some(value.into_owned());
        }
    }

    let link_code = link_code.ok_or(RobloxError::InvalidPrivateServerLink(
        "missing privateServerLinkCode query parameter",
    ))?;

    Ok(LaunchTarget::PrivateServerLink {
        place_id,
        link_code,
        access_code,
    })
}

fn is_valid_link_param(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\''))
}
