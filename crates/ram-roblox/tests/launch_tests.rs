//! Unit tests for launch URI formatting, ticket redaction, and private server link parsing.

use ram_core::{LaunchTarget, SecretString};
use ram_roblox::{RobloxError, build_launch_uri, build_launch_uri_at, parse_private_server_link};

const FAKE_TICKET: &str = "SYNTHETIC_TICKET_DO_NOT_LOG";

#[test]
fn build_launch_uri_place_id_format_and_redaction() {
    let ticket = SecretString::from(FAKE_TICKET);
    let uri = build_launch_uri_at(
        &LaunchTarget::PlaceId { place_id: 1818 },
        &ticket,
        424242,
        1_700_000_000_000,
    );

    assert_eq!(format!("{uri:?}"), "[REDACTED]");
    assert_eq!(format!("{uri}"), "[REDACTED]");

    let exposed = uri.expose_secret();
    assert!(exposed.starts_with(
        "roblox-player:1+launchmode:play+gameinfo:SYNTHETIC_TICKET_DO_NOT_LOG+launchtime:1700000000000+placelauncherurl:"
    ));
    assert!(exposed.ends_with("+browsertrackerid:424242"));
    assert!(exposed.contains("https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3F"));
    assert!(exposed.contains("request%3DRequestGame"));
    assert!(exposed.contains("placeId%3D1818"));
}

#[test]
fn build_launch_uri_place_job_encodes_job_id() {
    let ticket = SecretString::from(FAKE_TICKET);
    let uri = build_launch_uri_at(
        &LaunchTarget::PlaceJob {
            place_id: 12345,
            job_id: "job-id-with space&sym".to_owned(),
        },
        &ticket,
        777,
        10,
    );
    let exposed = uri.expose_secret();
    assert!(exposed.contains("RequestGameJob"));
    assert!(exposed.contains("placeId%3D12345"));
    assert!(exposed.contains("gameId%3Djob-id-with%2520space%2526sym"));
    assert!(exposed.ends_with("+browsertrackerid:777"));
}

#[test]
fn build_launch_uri_private_server_with_and_without_access_code() {
    let ticket = SecretString::from(FAKE_TICKET);
    let without_access = build_launch_uri_at(
        &LaunchTarget::PrivateServerLink {
            place_id: 555,
            link_code: "1234567890".to_owned(),
            access_code: None,
        },
        &ticket,
        9,
        1,
    );
    assert!(
        without_access
            .expose_secret()
            .contains("RequestPrivateGame")
    );
    assert!(
        without_access
            .expose_secret()
            .contains("linkCode%3D1234567890")
    );
    assert!(!without_access.expose_secret().contains("accessCode"));

    let with_access = build_launch_uri(
        &LaunchTarget::PrivateServerLink {
            place_id: 555,
            link_code: "1234567890".to_owned(),
            access_code: Some("access-uuid".to_owned()),
        },
        &ticket,
        9,
    );
    assert!(
        with_access
            .expose_secret()
            .contains("accessCode%3Daccess-uuid")
    );
}

#[test]
fn parse_private_server_link_accepts_official_roblox_hosts() {
    let target = parse_private_server_link(
        "https://www.roblox.com/games/1818/Crossroads?privateServerLinkCode=123456789012345",
    )
    .expect("valid www link");
    assert_eq!(
        target,
        LaunchTarget::PrivateServerLink {
            place_id: 1818,
            link_code: "123456789012345".to_owned(),
            access_code: None,
        }
    );

    let root = parse_private_server_link(
        "https://roblox.com/games/42?privateServerLinkCode=abc_123&accessCode=xyz-9",
    )
    .expect("valid root link");
    assert_eq!(
        root,
        LaunchTarget::PrivateServerLink {
            place_id: 42,
            link_code: "abc_123".to_owned(),
            access_code: Some("xyz-9".to_owned()),
        }
    );

    let web = parse_private_server_link(
        "  https://WEB.ROBLOX.COM/games/999/My-Game?privateServerLinkCode=code999  ",
    )
    .expect("valid web link");
    assert_eq!(
        web,
        LaunchTarget::PrivateServerLink {
            place_id: 999,
            link_code: "code999".to_owned(),
            access_code: None,
        }
    );
}

#[test]
fn parse_private_server_link_rejects_invalid_and_non_roblox_urls() {
    let invalid = [
        "",
        "not a url",
        "http://www.roblox.com/games/1818?privateServerLinkCode=123",
        "https://evil.com/games/1818?privateServerLinkCode=123",
        "https://www.roblox.com.evil.com/games/1818?privateServerLinkCode=123",
        "https://notroblox.com/games/1818?privateServerLinkCode=123",
        "https://user:pass@www.roblox.com/games/1818?privateServerLinkCode=123",
        "https://www.roblox.com:8443/games/1818?privateServerLinkCode=123",
        "https://www.roblox.com/users/1818?privateServerLinkCode=123",
        "https://www.roblox.com/games/0?privateServerLinkCode=123",
        "https://www.roblox.com/games/abc?privateServerLinkCode=123",
        "https://www.roblox.com/games/1818",
        "https://www.roblox.com/games/1818?privateServerLinkCode=",
        "https://www.roblox.com/games/1818?privateServerLinkCode=bad<script>",
        "javascript:alert(1)",
    ];

    for url in invalid {
        assert!(
            matches!(
                parse_private_server_link(url),
                Err(RobloxError::InvalidPrivateServerLink(_))
            ),
            "expected rejection for: {url}"
        );
    }
}
