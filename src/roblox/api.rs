//! Requests to the Roblox web services.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::core::json::{integer, truthy};
use crate::core::{Failure, Outcome};
use crate::net::{NetError, Reply, Request};
use crate::say;

/// Longer than this nobody waits for a name, whatever Roblox asks for.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// Waits between tries. Tests do not wait.
pub(crate) fn pause(time: Duration) {
    if !cfg!(test) {
        std::thread::sleep(time);
    }
}

/// Looking up user names is limited strictly.
fn wait_for_rate_limit() {
    const INTERVAL: Duration = Duration::from_secs(6);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(wait) = last.and_then(|last| INTERVAL.checked_sub(last.elapsed())) {
        say!("[Rate Limiter] Waiting {:.1}s before next API call...", wait.as_secs_f32());
        pause(wait);
    }
    *last = Some(Instant::now());
}

/// Name and ID of the account a cookie belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub id: u64,
    pub name: String,
}

pub fn authenticated_user(cookie: &str) -> Option<User> {
    let request = Request::get("https://users.roblox.com/v1/users/authenticated").cookie(cookie).timeout(3);
    match request.send().and_then(|reply| if reply.ok() { reply.json().map(Some) } else { Ok(None) }) {
        Ok(Some(data)) => Some(User {
            id: data["id"].as_u64()?,
            name: data["name"].as_str().filter(|name| !name.is_empty())?.to_owned(),
        }),
        Ok(None) => None,
        Err(error) => {
            say!("[ERROR] Error getting user info from API: {error}");
            None
        }
    }
}

pub fn universe_id(place_id: &str) -> Option<u64> {
    if !super::is_place_id(place_id) {
        return None;
    }
    let url = format!("https://apis.roblox.com/universes/v1/places/{place_id}/universe");
    let reply = Request::get(url).send().ok().filter(|reply| reply.ok())?;
    reply.json().ok()?["universeId"].as_u64().filter(|id| *id > 0)
}

pub fn game_name(place_id: &str) -> Option<String> {
    let url = format!("https://games.roblox.com/v1/games?universeIds={}", universe_id(place_id)?);
    let reply = Request::get(url).send().ok().filter(|reply| reply.ok())?;
    reply.json().ok()?["data"][0]["name"].as_str().map(str::to_owned)
}

/// Why Roblox did not answer a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// The cookie was refused.
    SignedOut,
    /// There were too many requests. Contains how long Roblox wants to be left alone.
    Limited(Option<Duration>),
    NoAnswer,
}

impl Unanswered {
    fn new(reply: &Reply) -> Self {
        match reply.status {
            401 | 403 => Self::SignedOut,
            429 => Self::Limited(reply.retry_after()),
            _ => Self::NoAnswer,
        }
    }
}

/// Requests that change something need this token.
pub fn csrf_token(cookie: &str) -> Option<String> {
    ask_token(cookie).ok()
}

fn ask_token(cookie: &str) -> Result<String, Unanswered> {
    let reply = Request::post("https://auth.roblox.com/v2/logout").cookie(cookie).send();
    let reply = reply.map_err(|error| {
        say!("[ERROR] Failed to get CSRF token: {error}");
        Unanswered::NoAnswer
    })?;
    reply.header("x-csrf-token").map(str::to_owned).ok_or_else(|| {
        say!("[ERROR] Failed to get CSRF token: Status {}", reply.status);
        Unanswered::new(&reply)
    })
}

/// The last token of every account, found by a checksum of the cookie.
fn tokens() -> MutexGuard<'static, BTreeMap<u64, String>> {
    static TOKENS: Mutex<BTreeMap<u64, String>> = Mutex::new(BTreeMap::new());
    TOKENS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sends a request that needs a token. The token is used again until Roblox refuses it.
fn send_with_token(request: &Request, cookie: &str) -> Result<Reply, Unanswered> {
    let mut hasher = DefaultHasher::new();
    cookie.hash(&mut hasher);
    let account = hasher.finish();
    let known = tokens().get(&account).cloned();
    let mut token = match known {
        Some(token) => token,
        None => ask_token(cookie)?,
    };
    let mut is_new = false;
    loop {
        let reply = request.clone().header("X-CSRF-TOKEN", &token).send().map_err(|error| {
            say!("[ERROR] Request to {} failed: {error}", request.url);
            Unanswered::NoAnswer
        })?;
        // The refusal of an old token contains the next one.
        if reply.status == 403
            && !is_new
            && let Some(next) = reply.header("x-csrf-token")
        {
            token = next.to_owned();
            is_new = true;
            continue;
        }
        if matches!(reply.status, 401 | 403) {
            tokens().remove(&account);
        } else {
            tokens().insert(account, token);
        }
        return Ok(reply);
    }
}

pub fn user_id_of(username: &str) -> Option<u64> {
    find_user_id(username, 3)
}

/// `tries` is how often the request is sent when it does not work.
pub fn find_user_id(username: &str, tries: u32) -> Option<u64> {
    let payload = json!({"usernames": [username], "excludeBannedUsers": false});
    for attempt in 0..tries {
        let step = format!("(Attempt {}/{tries})", attempt + 1);
        let last = attempt + 1 == tries;
        let backoff = Duration::from_secs(1 << attempt);
        wait_for_rate_limit();
        let reply = Request::post("https://users.roblox.com/v1/usernames/users").json(&payload).send();
        match reply.and_then(|reply| Ok((reply.ok().then(|| reply.json()).transpose()?, reply))) {
            Ok((Some(data), _)) => {
                let id = data["data"][0]["id"].as_u64();
                if id.is_none() {
                    say!("[WARNING] No user data found for username '{username}'");
                }
                return id;
            }
            Ok((None, reply)) if reply.status == 429 => {
                if last {
                    say!("[WARNING] Rate limited getting user ID for '{username}'. {step}");
                    break;
                }
                let wait = reply.retry_after().unwrap_or(backoff).min(LONGEST_WAIT);
                say!(
                    "[WARNING] Rate limited getting user ID for '{username}'. Retrying in {}s... {step}",
                    wait.as_secs()
                );
                pause(wait);
            }
            Ok((None, reply)) => {
                say!("[WARNING] API returned status {} for username '{username}'", reply.status);
                if !last {
                    say!("[WARNING] Retrying in {}s... {step}", backoff.as_secs());
                    pause(backoff);
                }
            }
            Err(error) => {
                match error {
                    NetError::Timeout(_) => {
                        say!("[ERROR] Timeout getting user ID for '{username}' {step}");
                    }
                    error => say!("[ERROR] Exception getting user ID for '{username}': {error} {step}"),
                }
                if !last {
                    pause(backoff);
                }
            }
        }
    }
    None
}

pub fn username_of(user_id: u64) -> Option<String> {
    let reply = Request::get(format!("https://users.roblox.com/v1/users/{user_id}")).send();
    match reply.and_then(|reply| Ok((reply.ok().then(|| reply.json()).transpose()?, reply.status))) {
        Ok((Some(data), _)) => {
            data["name"].as_str().or_else(|| data["displayName"].as_str()).map(str::to_owned)
        }
        Ok((None, status)) => {
            say!("[WARNING] Failed to get username for user ID {user_id}: Status {status}");
            None
        }
        Err(error) => {
            say!("[ERROR] Failed to get username for user ID {user_id}: {error}");
            None
        }
    }
}

/// Where a user is right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    /// On the website, in the app or in a game.
    pub online: bool,
    pub in_game: bool,
    pub place_id: Option<i64>,
    /// The first place of the game, a game can have several.
    pub root_place_id: Option<i64>,
    /// The server, only visible when the user can be joined.
    pub game_id: Option<String>,
    pub last_location: String,
}

impl Presence {
    fn read(data: &Value) -> Self {
        let in_game = data["userPresenceType"] == 2;
        Self {
            online: truthy(&data["userPresenceType"]),
            in_game,
            place_id: in_game.then(|| integer(&data["placeId"])).flatten(),
            root_place_id: in_game.then(|| integer(&data["rootPlaceId"])).flatten(),
            game_id: data["gameId"].as_str().filter(|_| in_game).map(str::to_owned),
            last_location: data["lastLocation"].as_str().unwrap_or("Unknown").to_owned(),
        }
    }
}

/// Asks for one user only. Roblox shows the game of an account to the account itself, others may not see it.
pub fn presence(user_id: u64, cookie: &str) -> Result<Presence, Unanswered> {
    ask_presence(&[user_id], cookie)?.first().map(Presence::read).ok_or(Unanswered::NoAnswer)
}

/// Where several users are, by user ID. Only for users who are not own accounts, see [`presence`].
pub fn presences(user_ids: &[u64], cookie: &str) -> Result<HashMap<u64, Presence>, Unanswered> {
    let mut found = HashMap::new();
    for part in user_ids.chunks(50) {
        let answer = ask_presence(part, cookie)?;
        found.extend(answer.iter().filter_map(|data| Some((data["userId"].as_u64()?, Presence::read(data)))));
    }
    Ok(found)
}

fn ask_presence(user_ids: &[u64], cookie: &str) -> Result<Vec<Value>, Unanswered> {
    let request = Request::post("https://presence.roblox.com/v1/presence/users")
        .cookie(cookie)
        .json(&json!({"userIds": user_ids}));
    let reply = send_with_token(&request, cookie)?;
    if !reply.ok() {
        say!("[ERROR] Presence API returned status {}", reply.status);
        return Err(Unanswered::new(&reply));
    }
    let answer = reply.json().ok().and_then(|mut answer| match answer["userPresences"].take() {
        Value::Array(list) => Some(list),
        _ => None,
    });
    answer.ok_or(Unanswered::NoAnswer)
}

/// Why a request for a connection did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Both are connected already.
    Already,
    Limited,
    /// Roblox asks whether a person does this, only the website can show that.
    Check,
    /// What Roblox says.
    Other(String),
}

/// Asks another user for a connection.
pub fn ask_for_connection(target: u64, cookie: &str) -> Result<(), Refused> {
    let request = Request::post(format!("https://friends.roblox.com/v1/users/{target}/request-friendship"));
    connection(&request.json(&json!({"friendshipOriginSourceType": "Unknown"})), cookie)
}

/// Accepts the request of another user.
pub fn accept_connection(requester: u64, cookie: &str) -> Result<(), Refused> {
    let request = Request::post(format!("https://friends.roblox.com/v1/users/{requester}/accept-friend-request"));
    connection(&request.json(&json!({})), cookie)
}

fn connection(request: &Request, cookie: &str) -> Result<(), Refused> {
    let reply = send_with_token(&request.clone().cookie(cookie), cookie).map_err(|problem| match problem {
        Unanswered::Limited(_) => Refused::Limited,
        Unanswered::SignedOut => Refused::Other("Roblox refused the cookie, sign in again".into()),
        Unanswered::NoAnswer => Refused::Other("Roblox did not answer".into()),
    })?;
    if reply.ok() {
        return Ok(());
    }
    if reply.header("rblx-challenge-id").is_some() {
        return Err(Refused::Check);
    }
    let answer = reply.json().unwrap_or_default();
    let error = &answer["errors"][0];
    Err(match (reply.status, error["code"].as_i64()) {
        (429, _) => Refused::Limited,
        (400, Some(5)) => Refused::Already,
        (401, _) => Refused::Other("Roblox refused the cookie, sign in again".into()),
        (status, _) => Refused::Other(error["message"].as_str().map_or(format!("HTTP {status}"), str::to_owned)),
    })
}

/// Somebody with both names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: u64,
    pub name: String,
    pub display_name: String,
}

/// The friends of a user. Deleted accounts without a name are left out.
pub fn friends(user_id: u64, cookie: &str) -> Result<Vec<Named>, Unanswered> {
    let no_answer = |error: NetError| {
        say!("[ERROR] Friends could not be loaded: {error}");
        Unanswered::NoAnswer
    };
    let url = format!("https://friends.roblox.com/v1/users/{user_id}/friends");
    let reply = Request::get(url).cookie(cookie).send().map_err(no_answer)?;
    if !reply.ok() {
        say!("[ERROR] Friends API returned status {}", reply.status);
        return Err(Unanswered::new(&reply));
    }
    let answer = reply.json().map_err(no_answer)?;
    let ids: Vec<u64> = answer["data"].as_array().into_iter().flatten().filter_map(|user| user["id"].as_u64()).collect();
    // The list of friends has no names any more.
    let mut friends = Vec::new();
    for part in ids.chunks(100) {
        let request = Request::post("https://users.roblox.com/v1/users");
        let reply = request.json(&json!({"userIds": part, "excludeBannedUsers": false})).send().map_err(no_answer)?;
        if !reply.ok() {
            say!("[ERROR] Users API returned status {}", reply.status);
            return Err(Unanswered::new(&reply));
        }
        let answer = reply.json().map_err(no_answer)?;
        friends.extend(answer["data"].as_array().into_iter().flatten().filter_map(|user| {
            let name = user["name"].as_str().filter(|name| !name.is_empty())?.to_owned();
            let display_name = user["displayName"].as_str().unwrap_or_default().to_owned();
            Some(Named { id: user["id"].as_u64()?, name, display_name })
        }));
    }
    Ok(friends)
}

fn no_connection(error: NetError) -> Failure {
    match error {
        NetError::Timeout(detail) => Failure::new(
            "NETWORK_TIMEOUT",
            "Roblox Request Timed Out",
            "Roblox did not respond in time. Check your connection and try again.",
        )
        .detail(detail),
        NetError::Unreachable(detail) => Failure::new(
            "NETWORK_UNAVAILABLE",
            "Roblox Could Not Be Reached",
            "Check your internet connection and try again.",
        )
        .detail(detail),
        NetError::Other(detail) => Failure::new(
            "NETWORK_REQUEST_FAILED",
            "Roblox Request Failed",
            "The authentication request could not be completed.",
        )
        .detail(detail),
    }
    .retryable()
}

fn request_failed(message: &str, detail: String, status: u16) -> Failure {
    Failure {
        retryable: status >= 500,
        ..Failure::new("AUTH_REQUEST_FAILED", "Roblox Authentication Failed", message).detail(detail)
    }
}

fn rejected(detail: String) -> Failure {
    Failure::new(
        "COOKIE_INVALID",
        "Account Cookie Invalid",
        "Roblox rejected this account cookie. Re-add or re-import the account.",
    )
    .detail(detail)
}

/// The one-time ticket the game client signs in with.
pub fn auth_ticket(cookie: &str) -> Outcome<String> {
    const TRIES: u32 = 4;
    if cookie.trim().is_empty() {
        return Err(Failure::new(
            "COOKIE_MISSING",
            "Account Cookie Missing",
            "This account does not have a Roblox security cookie.",
        ));
    }
    // After the last try nobody waits for another one.
    let wait_before_next = |attempt: u32, what: &str| {
        if attempt + 1 < TRIES {
            let wait = 1 << attempt;
            say!("[WARNING] {what} rate limited. Retrying in {wait}s.");
            pause(Duration::from_secs(wait));
        }
    };
    let request = Request::post("https://auth.roblox.com/v1/authentication-ticket/")
        .header("User-Agent", "Roblox/WinInet")
        .header("Referer", "https://www.roblox.com/develop")
        .header("RBX-For-Gameauth", "true")
        .header("Content-Type", "application/json")
        .cookie(cookie)
        .timeout(8);
    let limited = |detail: &str| {
        Failure::new(
            "RATE_LIMITED",
            "Roblox Rate Limit",
            "Roblox temporarily rate-limited authentication. Wait a moment and try again.",
        )
        .detail(detail)
        .retryable()
    };

    // The first request is always refused, the refusal contains the token.
    let mut token = None;
    for attempt in 0..TRIES {
        let reply = request.clone().send().map_err(no_connection)?;
        if reply.status == 403
            && let Some(found) = reply.header("x-csrf-token")
        {
            token = Some(found.to_owned());
            break;
        }
        match reply.status {
            status @ (401 | 403) => {
                say!("[ERROR] Authentication ticket rejected with HTTP {status}.");
                return Err(rejected(format!("Authentication ticket request returned HTTP {status}.")));
            }
            429 => wait_before_next(attempt, "Authentication ticket request"),
            status => {
                return Err(request_failed(
                    "Roblox did not accept the authentication request.",
                    format!("Initial authentication request returned HTTP {status}."),
                    status,
                ));
            }
        }
    }
    let Some(token) = token else {
        return Err(limited("The CSRF request remained rate limited after four attempts."));
    };

    let request = request.header("X-CSRF-TOKEN", token);
    for attempt in 0..TRIES {
        let reply = request.clone().send().map_err(no_connection)?;
        match reply.status {
            200 => {
                return reply.header("rbx-authentication-ticket").map(str::to_owned).ok_or_else(|| {
                    Failure::new(
                        "AUTH_TICKET_MISSING",
                        "Authentication Ticket Missing",
                        "Roblox responded without an authentication ticket. Try again shortly.",
                    )
                    .detail("HTTP 200 response did not include rbx-authentication-ticket.")
                    .retryable()
                });
            }
            status @ (401 | 403) => {
                return Err(rejected(format!("Ticket request returned HTTP {status}.")));
            }
            429 => wait_before_next(attempt, "Authentication ticket"),
            status => {
                return Err(request_failed(
                    "Roblox could not issue an authentication ticket.",
                    format!("Ticket request returned HTTP {status}."),
                    status,
                ));
            }
        }
    }
    Err(limited("The ticket request remained rate limited after four attempts."))
}

pub fn validate_cookie(cookie: &str) -> Outcome {
    if cookie.trim().is_empty() {
        return Err(Failure::new(
            "COOKIE_MISSING",
            "Account Cookie Missing",
            "No Roblox security cookie was provided.",
        ));
    }
    let reply = Request::get("https://users.roblox.com/v1/users/authenticated").cookie(cookie).timeout(8).send();
    let status = match reply {
        Ok(reply) => reply.status,
        Err(NetError::Timeout(detail)) => return Err(no_connection(NetError::Timeout(detail))),
        Err(error) => {
            return Err(Failure::new(
                "NETWORK_REQUEST_FAILED",
                "Roblox Could Not Be Reached",
                "The cookie could not be verified because Roblox could not be reached.",
            )
            .detail(error)
            .retryable());
        }
    };
    match status {
        200 => Ok(()),
        401 | 403 => Err(Failure::new(
            "COOKIE_INVALID",
            "Account Cookie Invalid",
            "Roblox rejected this account cookie. Copy a new cookie and try again.",
        )
        .detail(format!("Cookie validation returned HTTP {status}."))),
        429 => Err(Failure::new(
            "RATE_LIMITED",
            "Roblox Rate Limit",
            "Roblox temporarily rate-limited validation. Wait a moment and try again.",
        )
        .detail("Cookie validation returned HTTP 429.")
        .retryable()),
        _ => Err(Failure {
            retryable: status >= 500,
            ..Failure::new(
                "COOKIE_VALIDATION_FAILED",
                "Cookie Could Not Be Verified",
                "Roblox could not verify the account cookie. Try again shortly.",
            )
            .detail(format!("Cookie validation returned HTTP {status}."))
        }),
    }
}

/// First entry of a list field, used for the thumbnail services.
pub fn first_image(data: &Value) -> Option<String> {
    data["data"][0]["imageUrl"].as_str().filter(|url| !url.is_empty()).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::net::testing::{reply, reply_with, set};

    #[test]
    fn ticket_uses_the_token_from_the_refusal() {
        set(|request| {
            let token = request.headers.iter().find(|(name, _)| *name == "X-CSRF-TOKEN");
            match token {
                Some((_, value)) if value == "tok" => reply_with(200, "rbx-authentication-ticket", "T1"),
                _ => reply_with(403, "x-csrf-token", "tok"),
            }
        });
        assert_eq!(auth_ticket("c"), Ok("T1".into()));
    }

    #[test]
    fn ticket_problems_have_codes() {
        let code = |outcome: Outcome<String>| outcome.unwrap_err().code;
        assert_eq!(code(auth_ticket("  ")), "COOKIE_MISSING");
        set(|_| reply(401, ""));
        assert_eq!(code(auth_ticket("c")), "COOKIE_INVALID");
        set(|_| reply(429, ""));
        assert_eq!(code(auth_ticket("c")), "RATE_LIMITED");
        set(|_| reply(500, ""));
        let failure = auth_ticket("c").unwrap_err();
        assert_eq!((failure.code.as_str(), failure.retryable), ("AUTH_REQUEST_FAILED", true));
        set(|_| Err(NetError::Timeout("slow".into())));
        assert_eq!(code(auth_ticket("c")), "NETWORK_TIMEOUT");
        set(|_| Err(NetError::Unreachable("no".into())));
        assert_eq!(code(auth_ticket("c")), "NETWORK_UNAVAILABLE");
        let first = Cell::new(true);
        set(move |_| if first.replace(false) { reply_with(403, "x-csrf-token", "t") } else { reply(200, "") });
        assert_eq!(code(auth_ticket("c")), "AUTH_TICKET_MISSING");
    }

    #[test]
    fn user_lookup_tries_again() {
        let count = Rc::new(Cell::new(0));
        let seen = count.clone();
        set(move |_| {
            seen.set(seen.get() + 1);
            match seen.get() {
                1 => reply_with(429, "retry-after", "1"),
                2 => reply(502, ""),
                _ => reply(200, r#"{"data": [{"id": 12, "name": "Abc"}]}"#),
            }
        });
        assert_eq!(user_id_of("abc"), Some(12));
        assert_eq!(count.get(), 3);
        set(|_| reply(200, r#"{"data": []}"#));
        assert_eq!(user_id_of("abc"), None);
    }

    #[test]
    fn presence_hides_the_server_unless_in_game() {
        set(|request| {
            if request.url.contains("logout") {
                return reply_with(403, "x-csrf-token", "t");
            }
            reply(200, r#"{"userPresences": [{"userPresenceType": 2, "placeId": 5, "rootPlaceId": 4,
                "gameId": "g", "lastLocation": "X"}]}"#)
        });
        let expected = Presence {
            online: true,
            in_game: true,
            place_id: Some(5),
            root_place_id: Some(4),
            game_id: Some("g".into()),
            last_location: "X".into(),
        };
        assert_eq!(presence(1, "c"), Ok(expected));
    }

    #[test]
    fn a_token_is_used_until_it_is_refused() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let seen = sent.clone();
        let valid = Rc::new(Cell::new("first"));
        let current = valid.clone();
        set(move |request| {
            if request.url.contains("logout") {
                seen.borrow_mut().push("asked".to_owned());
                return reply_with(403, "x-csrf-token", current.get());
            }
            let token = request.headers.iter().find(|(name, _)| *name == "X-CSRF-TOKEN").unwrap().1.clone();
            seen.borrow_mut().push(token.clone());
            if token != current.get() {
                return reply_with(403, "x-csrf-token", current.get());
            }
            reply(200, r#"{"userPresences": [{"userPresenceType": 1}]}"#)
        });
        let check = || assert!(presence(1, "cookie of the token test").unwrap().online);
        check();
        check();
        valid.set("second");
        check();
        check();
        assert_eq!(*sent.borrow(), ["asked", "first", "first", "first", "second", "second"]);
    }

    #[test]
    fn a_missing_presence_has_a_reason() {
        for (status, expected) in [
            (401, Unanswered::SignedOut),
            (403, Unanswered::SignedOut),
            (429, Unanswered::Limited(Some(Duration::from_secs(7)))),
            (500, Unanswered::NoAnswer),
        ] {
            // The first request, for the token, and the one for the presence.
            set(move |_| reply_with(status, "retry-after", "7"));
            assert_eq!(presence(1, "cookie without a token"), Err(expected));
            set(move |request| {
                let asks = request.url.contains("logout");
                if asks { reply_with(403, "x-csrf-token", "t") } else { reply_with(status, "retry-after", "7") }
            });
            assert_eq!(presence(1, &format!("cookie for {status}")), Err(expected));
        }
        set(|_| Err(NetError::Timeout("slow".into())));
        assert_eq!(presence(1, "cookie without a token"), Err(Unanswered::NoAnswer));
    }

    #[test]
    fn cookie_validation() {
        for (status, code) in [(401, "COOKIE_INVALID"), (429, "RATE_LIMITED"), (404, "COOKIE_VALIDATION_FAILED")] {
            set(move |_| reply(status, ""));
            assert_eq!(validate_cookie("c").unwrap_err().code, code);
        }
        set(|_| reply(200, "{}"));
        assert_eq!(validate_cookie("c"), Ok(()));
    }
}
