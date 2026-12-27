//! The private servers an account owns.

use std::collections::HashSet;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::{Failure, Outcome, Stop};
use crate::net::{NetError, Reply, Request};
use crate::roblox::is_place_id;
use crate::say;

const ROOT: &str = "https://games.roblox.com";
const MOST_PAGES: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Server {
    pub id: String,
    pub place_id: String,
    pub game: String,
    pub name: String,
    pub active: bool,
    /// Empty when a new link has to be made first.
    pub link: String,
}

fn failure(code: &str, message: &str) -> Failure {
    Failure::new(code, "Private Server Manager", message)
}

fn cancelled() -> Failure {
    failure("CANCELLED", "Request cancelled.")
}

fn cookie_invalid() -> Failure {
    failure(
        "COOKIE_INVALID",
        "Roblox rejected this account cookie. Sign in again.",
    )
}

fn rate_limited() -> Failure {
    failure(
        "RATE_LIMITED",
        "Roblox is rate limiting requests. Please try again later.",
    )
}

fn invalid_answer(message: &str) -> Failure {
    failure("PRIVATE_SERVER_RESPONSE_INVALID", message)
}

fn no_connection(error: &NetError) -> Failure {
    match error {
        NetError::Timeout(_) => failure(
            "NETWORK_TIMEOUT",
            "Roblox did not respond in time. Try again.",
        ),
        _ => failure(
            "NETWORK_ERROR",
            "Could not connect to Roblox. Check your connection.",
        ),
    }
}

/// IDs come as numbers or as text.
fn id(value: Option<&Value>) -> String {
    let text = match value {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    };
    if is_place_id(&text) {
        text
    } else {
        String::new()
    }
}

fn text(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// What a request that was refused means.
fn refused(path: &str, reply: &Reply) -> Failure {
    if matches!(reply.status, 401 | 403) {
        return cookie_invalid();
    }
    let answer = reply.json().unwrap_or_default();
    let errors = answer.get("errors").and_then(Value::as_array);
    let codes: Vec<String> = errors
        .into_iter()
        .flatten()
        .map(|error| id(error.get("code")))
        .filter(|code| !code.is_empty())
        .take(10)
        .collect();
    let mut detail = format!("HTTP {} for {path}", reply.status);
    if !codes.is_empty() {
        detail += &format!("\nRoblox error code(s): {}", codes.join(", "));
    }
    if reply.status == 400 && codes == ["8"] && path.starts_with("/v1/vip-servers/") {
        let message = "The creator has disabled private servers for this game.";
        return failure("PRIVATE_SERVERS_DISABLED", message).detail(detail);
    }
    if reply.status == 400 && codes.iter().any(|code| code == "9001" || code == "9002") {
        return cookie_invalid().detail(detail);
    }
    failure(
        "PRIVATE_SERVER_REQUEST_FAILED",
        "Roblox could not return the private servers.",
    )
    .detail(detail)
}

/// Sends a request again when Roblox asks to slow down.
fn send(stop: &Stop, request: impl Fn() -> Request) -> Outcome<Reply> {
    for attempt in 0..3 {
        if stop.is_stopped() {
            return Err(cancelled());
        }
        let reply = request().send().map_err(|error| no_connection(&error))?;
        if reply.status != 429 {
            return Ok(reply);
        }
        let usual = f64::from(2 << attempt);
        let asked = reply
            .header("Retry-After")
            .and_then(|value| value.trim().parse::<f64>().ok());
        let pause = asked
            .filter(|pause| pause.is_finite())
            .unwrap_or(usual)
            .clamp(1.0, 15.0);
        if attempt < 2 && stop.wait(Duration::from_secs_f64(pause)) {
            return Err(cancelled());
        }
    }
    Err(rate_limited())
}

fn get(cookie: &str, stop: &Stop, path: &str, query: &str) -> Outcome<Value> {
    let url = format!("{ROOT}{path}{query}");
    let reply = send(stop, || Request::get(&url).cookie(cookie).timeout(10))?;
    if !reply.ok() {
        return Err(refused(path, &reply));
    }
    let answer = reply
        .json()
        .map_err(|_| invalid_answer("Roblox returned an unreadable response."))?;
    if !answer.is_object() {
        return Err(invalid_answer(
            "Roblox returned an unexpected response format.",
        ));
    }
    Ok(answer)
}

/// The link of a server. Only links to roblox.com are accepted.
fn link_of(detail: &Value, entry: &Value, place_id: &str) -> String {
    for data in [detail, entry] {
        for key in ["link", "privateServerLink", "shareLink"] {
            let Some(link) = text(data.get(key)) else {
                continue;
            };
            let link = if link.starts_with('/') {
                format!("https://www.roblox.com{link}")
            } else if link.starts_with("roblox.com/") || link.starts_with("www.roblox.com/") {
                format!("https://{link}")
            } else {
                link.to_owned()
            };
            if link.starts_with("https://roblox.com/")
                || link.starts_with("https://www.roblox.com/")
            {
                return link;
            }
        }
    }
    let root = detail.pointer("/game/rootPlace/id");
    let place_id = [id(root), id(entry.get("placeId")), place_id.to_owned()]
        .into_iter()
        .find(|id| is_place_id(id));
    let codes = [detail, entry].into_iter().flat_map(|data| {
        ["joinCode", "linkCode", "privateServerLinkCode"]
            .into_iter()
            .filter_map(|key| text(data.get(key)))
    });
    match (place_id, codes.map(encode).next()) {
        (Some(place_id), Some(code)) => {
            format!("https://www.roblox.com/games/{place_id}?privateServerLinkCode={code}")
        }
        _ => String::new(),
    }
}

/// Makes a text safe for a link.
pub fn encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded += &format!("%{byte:02X}");
        }
    }
    encoded
}

/// Calls `found` for every server the account owns, in one game or in all of them.
pub fn load(
    cookie: &str,
    user_id: &str,
    place_id: &str,
    stop: &Stop,
    found: &dyn Fn(Server),
) -> Outcome<usize> {
    if cookie.is_empty() {
        return Err(failure(
            "ACCOUNT_COOKIE_MISSING",
            "This account has no saved cookie. Sign in again.",
        ));
    }
    let one_game = !place_id.is_empty();
    if one_game && !is_place_id(place_id) {
        let message = "Enter a positive numeric Place ID or leave the field empty.";
        return Err(failure("PLACE_ID_INVALID", message));
    }
    if one_game && !is_place_id(user_id) {
        return Err(failure(
            "ACCOUNT_ID_MISSING",
            "Refresh this account before searching by Place ID.",
        ));
    }
    // The two lists name the ID of the server differently, and the other one is something else.
    let (path, query, id_field) = if one_game {
        (
            format!("/v1/games/{place_id}/private-servers"),
            "?limit=10",
            "vipServerId",
        )
    } else {
        let query = "?itemsPerPage=10&privateServersTab=MyPrivateServers";
        (
            "/v1/private-servers/my-private-servers".to_owned(),
            query,
            "privateServerId",
        )
    };
    let mut count = 0;
    let mut known = HashSet::new();
    let mut cursors = HashSet::new();
    let mut cursor = String::new();
    for _ in 0..MOST_PAGES {
        let page = get(
            cookie,
            stop,
            &path,
            &format!("{query}&cursor={}", encode(&cursor)),
        )?;
        let entries = page.get("data").and_then(Value::as_array).ok_or_else(|| {
            invalid_answer(
                "Roblox returned an unexpected server list. Check the Console for details.",
            )
            .detail("The response did not contain a data list.")
        })?;
        for entry in entries {
            if one_game && id(entry.pointer("/owner/id")) != user_id {
                continue;
            }
            let server_id = id(entry.get(id_field));
            if server_id.is_empty() {
                let message = "Roblox returned a server without a valid private server ID.";
                return Err(invalid_answer(message)
                    .detail(format!("Missing or invalid {id_field} in {path}.")));
            }
            if !known.insert(server_id.clone()) {
                continue;
            }
            let detail = match get(cookie, stop, &format!("/v1/vip-servers/{server_id}"), "") {
                Err(failure) if failure.code == "PRIVATE_SERVERS_DISABLED" => continue,
                detail => detail?,
            };
            count += 1;
            found(describe(&detail, entry, &server_id, place_id));
        }
        let Some(next) = page
            .get("nextPageCursor")
            .and_then(Value::as_str)
            .filter(|next| !next.is_empty())
        else {
            return Ok(count);
        };
        next.clone_into(&mut cursor);
        if !cursors.insert(cursor.clone()) {
            return Err(invalid_answer(
                "Roblox returned a repeated or invalid page cursor.",
            ));
        }
    }
    let message = "Too many server pages. Narrow the search with a Place ID.";
    Err(failure("PRIVATE_SERVER_PAGE_LIMIT", message))
}

fn describe(detail: &Value, entry: &Value, server_id: &str, place_id: &str) -> Server {
    let root = detail.pointer("/game/rootPlace");
    let root_id = id(root.and_then(|root| root.get("id")));
    let link = link_of(detail, entry, place_id);
    if link.is_empty() {
        say!("[WARNING] Private server {server_id} has no usable join link.");
    }
    let places = [
        root_id.clone(),
        id(entry.get("placeId")),
        place_id.to_owned(),
    ];
    let game = text(detail.pointer("/game/name"))
        .or_else(|| text(root?.get("name")))
        .map(str::to_owned);
    Server {
        id: server_id.to_owned(),
        place_id: places
            .into_iter()
            .find(|id| !id.is_empty())
            .unwrap_or_default(),
        game: game
            .or(Some(root_id).filter(|id| !id.is_empty()))
            .unwrap_or_else(|| "Unknown Game".into()),
        name: text(detail.get("name"))
            .or_else(|| text(entry.get("name")))
            .unwrap_or(server_id)
            .to_owned(),
        active: detail
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        link,
    }
}

/// Makes a new link for a server. The old one stops working.
pub fn new_link(cookie: &str, server_id: &str, place_id: &str, stop: &Stop) -> Outcome<String> {
    if cookie.is_empty() {
        return Err(failure(
            "ACCOUNT_COOKIE_MISSING",
            "This account has no saved cookie. Sign in again.",
        ));
    }
    if !is_place_id(server_id) {
        let message = "Roblox did not provide a valid private server ID.";
        return Err(failure("PRIVATE_SERVER_ID_INVALID", message));
    }
    let reply = send(stop, || {
        Request::post("https://auth.roblox.com/v2/logout")
            .cookie(cookie)
            .timeout(10)
    })?;
    let Some(token) = reply.header("x-csrf-token") else {
        if matches!(reply.status, 401 | 403) {
            return Err(cookie_invalid());
        }
        return Err(failure(
            "CSRF_TOKEN_FAILED",
            "Roblox could not authorize the link change. Try again.",
        ));
    };
    let path = format!("/v1/vip-servers/{server_id}");
    let reply = send(stop, || {
        Request::patch(format!("{ROOT}{path}"))
            .cookie(cookie)
            .header("X-CSRF-TOKEN", token)
            .json(&json!({"newJoinCode": true}))
            .timeout(10)
    })?;
    match reply.status {
        200 => {}
        401 | 403 => return Err(cookie_invalid()),
        status => {
            let message = "Roblox could not generate the server link.";
            let detail = format!("HTTP {status} for {path}");
            return Err(failure("PRIVATE_SERVER_LINK_FAILED", message).detail(detail));
        }
    }
    let mut link = link_of(&reply.json().unwrap_or_default(), &Value::Null, place_id);
    if link.is_empty() {
        link = link_of(&get(cookie, stop, &path, "")?, &Value::Null, place_id);
    }
    if link.is_empty() {
        let message = "Roblox generated the join code but did not return a usable link.";
        return Err(failure("PRIVATE_SERVER_LINK_UNAVAILABLE", message));
    }
    Ok(link)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::net::testing::{reply, reply_with, set};

    fn all(place_id: &str) -> Outcome<Vec<Server>> {
        let found = RefCell::new(Vec::new());
        load("c", "7", place_id, &Stop::new(), &|server| {
            found.borrow_mut().push(server)
        })?;
        Ok(found.into_inner())
    }

    #[test]
    fn servers_of_every_page_are_listed_once() {
        set(|request| {
            let url = request.url.as_str();
            if url.contains("/vip-servers/1") {
                reply(
                    200,
                    r#"{"name":"Mine","active":true,"joinCode":"a b","game":{"name":"G","rootPlace":{"id":5}}}"#,
                )
            } else if url.contains("/vip-servers/2") {
                reply(400, r#"{"errors":[{"code":8}]}"#)
            } else if url.ends_with("cursor=") {
                reply(
                    200,
                    r#"{"data":[{"privateServerId":1},{"privateServerId":2}],"nextPageCursor":"n"}"#,
                )
            } else {
                reply(
                    200,
                    r#"{"data":[{"privateServerId":1}],"nextPageCursor":null}"#,
                )
            }
        });
        let expected = Server {
            id: "1".into(),
            place_id: "5".into(),
            game: "G".into(),
            name: "Mine".into(),
            active: true,
            link: "https://www.roblox.com/games/5?privateServerLinkCode=a%20b".into(),
        };
        assert_eq!(all("").unwrap(), [expected]);
    }

    #[test]
    fn problems_have_their_own_codes() {
        assert_eq!(all("x").unwrap_err().code, "PLACE_ID_INVALID");
        set(|_| reply(401, ""));
        assert_eq!(all("").unwrap_err().code, "COOKIE_INVALID");
        set(|_| reply(200, "[]"));
        assert_eq!(all("").unwrap_err().code, "PRIVATE_SERVER_RESPONSE_INVALID");
        set(|_| reply(200, r#"{"data":[],"nextPageCursor":"same"}"#));
        assert_eq!(all("").unwrap_err().code, "PRIVATE_SERVER_RESPONSE_INVALID");
    }

    #[test]
    fn only_links_to_roblox_are_used() {
        let link = |link: &str| link_of(&json!({"link": link}), &Value::Null, "");
        assert_eq!(link("/games/1?x"), "https://www.roblox.com/games/1?x");
        assert_eq!(link("www.roblox.com/share"), "https://www.roblox.com/share");
        assert_eq!(link("https://roblox.com.example.org/"), "");
        assert_eq!(link("http://www.roblox.com/"), "");
    }

    #[test]
    fn a_new_link_needs_a_token() {
        set(|request| match request.url.contains("logout") {
            true => reply_with(403, "x-csrf-token", "t"),
            false => reply(200, r#"{"joinCode":"new"}"#),
        });
        let link = new_link("c", "9", "5", &Stop::new()).unwrap();
        assert_eq!(
            link,
            "https://www.roblox.com/games/5?privateServerLinkCode=new"
        );
    }
}
