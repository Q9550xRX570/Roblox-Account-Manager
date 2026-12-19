//! Offline `wiremock` integration tests for `RobloxClient`.
//! Zero real cookies or live Roblox endpoints are ever used here.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ram_core::{PresenceState, SecretString};
use ram_roblox::{ClientConfig, HeadshotSize, RobloxClient, RobloxEndpoints, RobloxError};
use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const FAKE_COOKIE_A: &str = "_|WARNING:-TEST-FAKE-COOKIE-ALPHA|_";
const FAKE_COOKIE_B: &str = "_|WARNING:-TEST-FAKE-COOKIE-BETA|_";
const FAKE_TICKET: &str = "FAKE-AUTH-TICKET-99999";

fn mock_client(server: &MockServer) -> RobloxClient {
    RobloxClient::with_config(ClientConfig::for_mock(server.uri())).expect("valid mock config")
}

struct SequenceResponder {
    counter: Arc<AtomicUsize>,
    responses: Vec<ResponseTemplate>,
}

impl Respond for SequenceResponder {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let idx = self.counter.fetch_add(1, Ordering::SeqCst);
        self.responses
            .get(idx)
            .cloned()
            .unwrap_or_else(|| self.responses.last().cloned().unwrap())
    }
}

#[tokio::test]
async fn authenticated_user_happy_path() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .and(header(
            "cookie",
            format!(".ROBLOSECURITY={FAKE_COOKIE_A}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 123456,
            "name": "TestBuilder",
            "displayName": "Test Builder"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let user = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect("expected user");

    assert_eq!(user.id, 123456);
    assert_eq!(user.name, "TestBuilder");
    assert_eq!(user.display_name, "Test Builder");
}

#[tokio::test]
async fn authenticated_user_401_is_redacted() {
    let server = MockServer::start().await;
    let leaked_sentinel = "SENSITIVE_ECHOED_BODY_TOKEN";

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .respond_with(ResponseTemplate::new(401).set_body_string(format!(
            "{{\"errors\":[{{\"message\":\"bad cookie {FAKE_COOKIE_A} {leaked_sentinel}\"}}]}}"
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("expected 401");

    assert_eq!(err, RobloxError::Unauthorized);
    let debug = format!("{err:?}");
    let display = format!("{err}");
    assert!(!debug.contains(FAKE_COOKIE_A));
    assert!(!debug.contains(leaked_sentinel));
    assert!(!display.contains(FAKE_COOKIE_A));
    assert!(!display.contains(leaked_sentinel));
}

#[tokio::test]
async fn authenticated_user_malformed_payload_is_redacted() {
    let server = MockServer::start().await;
    let sentinel = "SECRET_JSON_FRAGMENT";

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(format!("{{\"id\": \"{sentinel}\"")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("expected malformed payload");

    assert!(matches!(err, RobloxError::MalformedPayload { .. }));
    assert!(!format!("{err:?}").contains(sentinel));
    assert!(!format!("{err}").contains(sentinel));
}

#[tokio::test]
async fn invalid_cookies_rejected_without_network() {
    let server = MockServer::start().await;
    let client = mock_client(&server);

    for bad in ["", "   ", "bad\r\ncookie", "bad;cookie", "bad\0cookie"] {
        let err = client
            .get_authenticated_user(&SecretString::from(bad))
            .await
            .expect_err("bad cookie must fail");
        assert_eq!(err, RobloxError::InvalidCookie);
    }

    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn fetch_auth_ticket_retries_once_with_csrf_and_redacts_ticket() {
    let server = MockServer::start().await;
    let counter = Arc::new(AtomicUsize::new(0));
    let responder = SequenceResponder {
        counter: counter.clone(),
        responses: vec![
            ResponseTemplate::new(403).insert_header("x-csrf-token", "test-csrf-token-1"),
            ResponseTemplate::new(200).insert_header("rbx-authentication-ticket", FAKE_TICKET),
        ],
    };

    Mock::given(method("POST"))
        .and(path("/v1/authentication-ticket"))
        .and(header("referer", "https://www.roblox.com/"))
        .and(header("origin", "https://www.roblox.com"))
        .respond_with(responder)
        .expect(2)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let ticket = client
        .fetch_auth_ticket(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect("expected ticket after CSRF retry");

    assert_eq!(ticket.expose_secret(), FAKE_TICKET);
    assert_eq!(format!("{ticket:?}"), "[REDACTED]");
    assert_eq!(format!("{ticket}"), "[REDACTED]");

    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].headers.get("x-csrf-token").is_none());
    assert_eq!(
        reqs[1]
            .headers
            .get("x-csrf-token")
            .unwrap()
            .to_str()
            .unwrap(),
        "test-csrf-token-1"
    );
}

#[tokio::test]
async fn fetch_auth_ticket_stops_after_single_csrf_retry() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/v1/authentication-ticket"))
        .respond_with(ResponseTemplate::new(403).insert_header("x-csrf-token", "always-rejected"))
        .expect(2)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .fetch_auth_ticket(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("double 403 must stop");

    assert_eq!(err, RobloxError::CsrfRejected);
}

#[tokio::test]
async fn fetch_auth_ticket_403_without_csrf_header_returns_forbidden() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/v1/authentication-ticket"))
        .respond_with(ResponseTemplate::new(403))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .fetch_auth_ticket(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("expected forbidden");

    assert_eq!(err, RobloxError::Forbidden);
}

#[tokio::test]
async fn fetch_auth_ticket_missing_header_errors() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/v1/authentication-ticket"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .fetch_auth_ticket(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("expected missing ticket error");

    assert_eq!(err, RobloxError::MissingAuthTicket);
}

#[tokio::test]
async fn get_presences_maps_all_states_and_retries_csrf() {
    let server = MockServer::start().await;
    let counter = Arc::new(AtomicUsize::new(0));
    let responder = SequenceResponder {
        counter,
        responses: vec![
            ResponseTemplate::new(403).insert_header("x-csrf-token", "presence-csrf"),
            ResponseTemplate::new(200).set_body_json(json!({
                "userPresences": [
                    { "userPresenceType": 0, "userId": 1 },
                    { "userPresenceType": 1, "userId": 2, "lastLocation": "Website" },
                    {
                        "userPresenceType": 2,
                        "userId": 3,
                        "lastLocation": "Playing Demo",
                        "placeId": 1001,
                        "rootPlaceId": 1000,
                        "gameId": "job-abc",
                        "universeId": 500
                    },
                    { "userPresenceType": 3, "userId": 4, "lastLocation": "Studio" },
                    { "userPresenceType": 4, "userId": 5 },
                    { "userPresenceType": 99, "userId": 6 }
                ]
            })),
        ],
    };

    Mock::given(method("POST"))
        .and(path("/v1/presence/users"))
        .respond_with(responder)
        .expect(2)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let cookie = SecretString::from(FAKE_COOKIE_A);
    assert!(client.get_presences(&cookie, &[]).await.unwrap().is_empty());

    let presences = client
        .get_presences(&cookie, &[1, 2, 3, 4, 5, 6])
        .await
        .expect("expected presences");
    assert_eq!(presences.len(), 6);
    assert_eq!(presences[0].presence, PresenceState::Offline);
    assert_eq!(presences[1].presence, PresenceState::Online);
    assert_eq!(
        presences[2].presence,
        PresenceState::InGame {
            place_id: Some(1001),
            root_place_id: Some(1000),
            job_id: Some("job-abc".to_owned()),
            last_location: Some("Playing Demo".to_owned()),
        }
    );
    assert_eq!(presences[2].universe_id, Some(500));
    assert_eq!(
        presences[3].presence,
        PresenceState::InStudio {
            last_location: Some("Studio".to_owned()),
        }
    );
    assert_eq!(presences[4].presence, PresenceState::Invisible);
    assert_eq!(presences[5].presence, PresenceState::Unknown);
}

#[tokio::test]
async fn get_presences_chunks_batches_of_50() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/presence/users"))
        .respond_with(|req: &Request| {
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            let ids = body["userIds"].as_array().unwrap();
            assert!(ids.len() <= 50);
            let presences: Vec<_> = ids
                .iter()
                .map(|id| json!({ "userPresenceType": 1, "userId": id }))
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({ "userPresences": presences }))
        })
        .expect(2)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let ids: Vec<u64> = (1..=51).collect();
    let result = client
        .get_presences(&SecretString::from(FAKE_COOKIE_A), &ids)
        .await
        .expect("expected chunked presences");
    assert_eq!(result.len(), 51);
}

#[tokio::test]
async fn get_headshot_thumbnails_happy_path_and_empty() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/users/avatar-headshot"))
        .and(query_param("userIds", "11,22"))
        .and(query_param("size", "150x150"))
        .and(query_param("format", "Png"))
        .and(query_param("isCircular", "false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {
                    "targetId": 11,
                    "state": "Completed",
                    "imageUrl": "https://tr.rbxcdn.com/example-11.png"
                },
                {
                    "targetId": 22,
                    "state": "Pending",
                    "imageUrl": null
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    assert!(
        client
            .get_headshot_thumbnails(&[], HeadshotSize::Px48)
            .await
            .unwrap()
            .is_empty()
    );

    let thumbs = client
        .get_headshot_thumbnails(&[11, 22], HeadshotSize::Px150)
        .await
        .expect("expected thumbnails");
    assert_eq!(thumbs.len(), 2);
    assert_eq!(thumbs[0].target_id, 11);
    assert_eq!(thumbs[0].state, "Completed");
    assert_eq!(
        thumbs[0].image_url.as_deref(),
        Some("https://tr.rbxcdn.com/example-11.png")
    );
    assert_eq!(thumbs[1].image_url, None);
}

#[tokio::test]
async fn get_place_details_happy_path() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/games/multiget-place-details"))
        .and(header(
            "cookie",
            format!(".ROBLOSECURITY={FAKE_COOKIE_A}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "placeId": 1818,
                "name": "Classic Crossroads",
                "description": "Retro battleground",
                "universeId": 13058,
                "universeRootPlaceId": 1818,
                "isPlayable": true,
                "builder": "Roblox",
                "builderId": 1,
                "url": "https://www.roblox.com/games/1818/Classic-Crossroads"
            },
            {
                "placeId": 2020,
                "name": "Test Place",
                "universeId": 9999
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let details = client
        .get_place_details(&SecretString::from(FAKE_COOKIE_A), &[1818, 2020])
        .await
        .expect("expected place details");

    assert_eq!(details.len(), 2);
    assert_eq!(details[0].place_id, 1818);
    assert_eq!(details[0].name, "Classic Crossroads");
    assert!(details[0].is_playable);
    assert_eq!(details[1].place_id, 2020);
    assert!(!details[1].is_playable);

    let reqs = server.received_requests().await.unwrap();
    let query = reqs[0].url.query().unwrap_or("");
    assert!(query.contains("placeIds=1818"));
    assert!(query.contains("placeIds=2020"));
}

#[tokio::test]
async fn rate_limit_429_retry_after_recovers() {
    let server = MockServer::start().await;
    let counter = Arc::new(AtomicUsize::new(0));
    let responder = SequenceResponder {
        counter,
        responses: vec![
            ResponseTemplate::new(429).insert_header("Retry-After", "0"),
            ResponseTemplate::new(200).set_body_json(json!({
                "id": 7,
                "name": "Recovered",
                "displayName": "Recovered"
            })),
        ],
    };

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .respond_with(responder)
        .expect(2)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let user = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect("should recover after 429");
    assert_eq!(user.id, 7);
}

#[tokio::test]
async fn rate_limit_429_exhausts_backoff_and_caps_retry_after() {
    let server = MockServer::start().await;
    let mut cfg = ClientConfig::for_mock(server.uri());
    cfg.max_rate_limit_retries = 2;
    cfg.base_backoff = Duration::from_millis(5);
    cfg.max_backoff = Duration::from_millis(20);
    let client = RobloxClient::with_config(cfg).expect("valid config");

    // Large Retry-After header must be clamped to max_backoff so tests/apps never hang.
    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "999999"))
        .expect(3)
        .mount(&server)
        .await;

    let err = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("expected RateLimited");

    assert_eq!(err, RobloxError::RateLimited { retry_after_ms: 20 });
}

#[tokio::test]
async fn server_500_discards_body_and_cookies_stay_isolated() {
    let server = MockServer::start().await;
    let sentinel = "SECRET_500_BODY_CONTENT";

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .and(header(
            "cookie",
            format!(".ROBLOSECURITY={FAKE_COOKIE_A}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(500).set_body_string(sentinel))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .and(header(
            "cookie",
            format!(".ROBLOSECURITY={FAKE_COOKIE_B}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 99,
            "name": "BetaUser",
            "displayName": "Beta"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("expected 500");
    assert_eq!(err, RobloxError::HttpStatus { status: 500 });
    assert!(!format!("{err:?}").contains(sentinel));
    assert!(!format!("{err}").contains(sentinel));

    let beta = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_B))
        .await
        .expect("second account must remain isolated");
    assert_eq!(beta.id, 99);
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let server = MockServer::start().await;
    let target = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/v1/users/authenticated"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/steal", target.uri()).as_str()),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = mock_client(&server);
    let err = client
        .get_authenticated_user(&SecretString::from(FAKE_COOKIE_A))
        .await
        .expect_err("302 must not be followed");
    assert_eq!(err, RobloxError::HttpStatus { status: 302 });
    assert!(target.received_requests().await.unwrap().is_empty());
}

#[test]
fn config_rejects_insecure_non_loopback_http() {
    let cfg = ClientConfig {
        endpoints: RobloxEndpoints::with_base_url("http://example.com"),
        allow_loopback_http: true,
        ..ClientConfig::default()
    };
    assert!(matches!(
        RobloxClient::with_config(cfg),
        Err(RobloxError::InvalidConfig(_))
    ));

    let prod_cfg = ClientConfig {
        endpoints: RobloxEndpoints::with_base_url("http://127.0.0.1:8080"),
        allow_loopback_http: false,
        ..ClientConfig::default()
    };
    assert!(matches!(
        RobloxClient::with_config(prod_cfg),
        Err(RobloxError::InvalidConfig(_))
    ));
}
