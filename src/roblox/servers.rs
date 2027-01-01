//! Public servers of a game and where they are.

use std::net::Ipv4Addr;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::{Failure, Outcome, uuid};
use crate::net::{NetError, Reply, Request};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub job_id: String,
    pub playing: i64,
    pub most: i64,
}

impl Server {
    pub fn has_room_for(&self, accounts: i64) -> bool {
        self.playing + accounts <= self.most
    }
}

/// The hundred public servers with the fewest players. Roblox allows this three times a minute.
pub fn emptiest(place_id: &str) -> Outcome<Vec<Server>> {
    Ok(list(place_id, "sortOrder=Asc")?.servers)
}

/// A hundred servers, and where the list goes on.
pub struct Page {
    pub servers: Vec<Server>,
    pub next: Option<String>,
}

/// The public servers with the most players that are not full, a hundred at a time. `from` is where the last page ended.
pub fn fullest(place_id: &str, from: Option<&str>) -> Outcome<Page> {
    let mut options = "sortOrder=Desc&excludeFullGames=true".to_owned();
    if let Some(from) = from {
        // Letters, digits and what belongs to Base64, nothing else is needed.
        let from =
            from.replace('%', "%25").replace('+', "%2B").replace('/', "%2F").replace('=', "%3D").replace('&', "%26");
        options = format!("{options}&cursor={from}");
    }
    list(place_id, &options)
}

fn list(place_id: &str, options: &str) -> Outcome<Page> {
    if !super::is_place_id(place_id) {
        let text = "The Place ID can only contain digits.";
        return Err(Failure::new("PLACE_ID_INVALID", "Invalid Place ID", text));
    }
    let failed = |detail: String| {
        let text = "Roblox could not return the public server list.";
        Failure::new("SERVER_LIST_FAILED", "Server List Could Not Be Loaded", text).detail(detail).retryable()
    };
    let url = format!("https://games.roblox.com/v1/games/{place_id}/servers/Public?{options}&limit=100");
    let reply = Request::get(&url).timeout(10).send().map_err(|error| match error {
        NetError::Timeout(detail) => {
            let text = "Roblox did not return the server list in time.";
            Failure::new("SERVER_LIST_TIMEOUT", "Server List Timed Out", text).detail(detail).retryable()
        }
        error => failed(error.to_string()),
    })?;
    if reply.status == 429 {
        let text = "Roblox shows the list of servers only three times a minute. Wait a minute and try again.";
        return Err(Failure::new("SERVER_LIST_LIMITED", "Too Many Requests", text).retryable());
    }
    if !reply.ok() {
        return Err(failed(format!("HTTP {}", reply.status)));
    }
    let answer = reply.json().map_err(|error| failed(error.to_string()))?;
    let servers = answer["data"].as_array().into_iter().flatten().filter_map(|server| {
        let job_id = server["id"].as_str()?.to_owned();
        Some(Server { job_id, playing: server["playing"].as_i64()?, most: server["maxPlayers"].as_i64()? })
    });
    let next = answer["nextPageCursor"].as_str().filter(|next| !next.is_empty()).map(str::to_owned);
    Ok(Page { servers: servers.collect(), next })
}

/// Why nobody knows where a server is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoAddress {
    SignedOut,
    /// Too many questions.
    Limited,
    /// The server is full or has ended.
    NoRoom(String),
    /// What Roblox said instead.
    Refused(String),
}

/// What Roblox answers in place of an address when nobody can join: the server has ended, or it is full.
const NO_ROOM: [i64; 3] = [5, 6, 22];

/// Whether an address can be reached from everywhere. Roblox also names the ones inside of its network.
pub fn is_public(address: Ipv4Addr) -> bool {
    !(address.is_private() || address.is_loopback() || address.is_link_local() || address.is_unspecified())
}

/// Asks like a client that wants to join, without joining. There is no documentation for this, but every client does it.
pub fn address_of(place_id: &str, job_id: &str, cookie: &str) -> Result<Ipv4Addr, NoAddress> {
    let refused = |text: &str| NoAddress::Refused(text.to_owned());
    let place: i64 = place_id.parse().map_err(|_| refused("The Place ID is not a number."))?;
    let request = Request::post("https://gamejoin.roblox.com/v1/join-game-instance")
        .header("User-Agent", "Roblox/WinInet")
        .header("Referer", format!("https://www.roblox.com/games/{place}/"))
        .json(&json!({
            "placeId": place,
            "gameId": job_id,
            "gameJoinAttemptId": uuid::new(),
            "isPlayTogetherGame": false,
        }))
        .cookie(cookie)
        .timeout(8);
    let send = |request: Request| request.send().map_err(|error| NoAddress::Refused(error.to_string()));
    let mut reply: Reply = send(request.clone())?;
    if reply.status == 403
        && let Some(token) = reply.header("x-csrf-token").map(str::to_owned)
    {
        reply = send(request.header("X-CSRF-TOKEN", token))?;
    }
    match reply.status {
        200 => {}
        401 => return Err(NoAddress::SignedOut),
        429 => return Err(NoAddress::Limited),
        status => return Err(NoAddress::Refused(format!("HTTP {status}"))),
    }
    let answer = reply.json().map_err(|error| NoAddress::Refused(error.to_string()))?;
    read_address(&answer).ok_or_else(|| {
        // Only the number and the sentence, an answer can also contain a ticket.
        let text = answer["message"].as_str().unwrap_or("no address in the answer");
        let text = format!("status {}: {}", answer["status"], text.chars().take(120).collect::<String>());
        let has_no_room = answer["status"].as_i64().is_some_and(|status| NO_ROOM.contains(&status));
        if has_no_room { NoAddress::NoRoom(text) } else { NoAddress::Refused(text) }
    })
}

/// Whether one more account can join a server. Nothing when Roblox does not tell it.
pub fn has_room(place_id: &str, job_id: &str, cookie: &str) -> Option<bool> {
    match address_of(place_id, job_id, cookie) {
        Ok(_) => Some(true),
        Err(NoAddress::NoRoom(_)) => Some(false),
        Err(_) => None,
    }
}

/// Servers behind the protection of Roblox have their public address in `UdmuxEndpoints`, the others in the other fields.
fn read_address(answer: &Value) -> Option<Ipv4Addr> {
    let script = &answer["joinScript"];
    let lists = ["UdmuxEndpoints", "ServerConnections"].map(|name| script[name].as_array());
    let addresses = lists.into_iter().flatten().flatten().map(|entry| &entry["Address"]);
    let mut addresses = addresses.chain([&script["MachineAddress"]]).filter_map(|text| text.as_str()?.parse().ok());
    addresses.find(|address| is_public(*address))
}

/// How long to wait between two questions.
pub const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 250 });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, reply_with, set};

    #[test]
    fn the_list_says_who_has_room() {
        set(|_| {
            // Two servers of a real answer had neither `ping` nor `fps`.
            reply(
                200,
                r#"{"previousPageCursor":null,"nextPageCursor":"x","data":[
                    {"id":"a","maxPlayers":9,"playing":2,"playerTokens":[],"players":[],"fps":59.9,"ping":209},
                    {"id":"b","maxPlayers":9,"playing":3,"playerTokens":[],"players":[]},{"id":"broken"}]}"#,
            )
        });
        let servers = emptiest("1").unwrap();
        let room: Vec<bool> = servers.iter().map(|server| server.has_room_for(7)).collect();
        assert_eq!((servers[0].job_id.as_str(), room), ("a", vec![true, false]));
        set(|_| reply(429, ""));
        assert_eq!(emptiest("1").unwrap_err().code, "SERVER_LIST_LIMITED");
        set(|_| reply(500, ""));
        assert_eq!(emptiest("1").unwrap_err().code, "SERVER_LIST_FAILED");
        assert_eq!(emptiest("x&y").unwrap_err().code, "PLACE_ID_INVALID");
    }

    #[test]
    fn the_full_end_of_the_list_goes_on() {
        set(|request| {
            assert!(request.url.contains("sortOrder=Desc&excludeFullGames=true"), "{}", request.url);
            match request.url.contains("&cursor=a%2Bb%3D&") {
                true => reply(200, r#"{"nextPageCursor":null,"data":[{"id":"b","maxPlayers":9,"playing":7}]}"#),
                false => reply(200, r#"{"nextPageCursor":"a+b=","data":[{"id":"a","maxPlayers":9,"playing":8}]}"#),
            }
        });
        let first = fullest("1", None).unwrap();
        assert_eq!((first.servers[0].playing, first.next.as_deref()), (8, Some("a+b=")));
        let second = fullest("1", first.next.as_deref()).unwrap();
        assert_eq!((second.servers[0].playing, second.next), (7, None));
    }

    #[test]
    fn the_public_address_of_a_server_is_found() {
        let ask = |status: u16, text: &'static str| {
            set(move |request| {
                assert!(request.url.starts_with("https://gamejoin.roblox.com/"));
                reply(status, text)
            });
            address_of("10", "job", "c")
        };
        let udmux = r#"{"jobId":"job","status":2,"authenticationTicket":"secret","joinScript":{
            "MachineAddress":"10.30.1.72","ServerPort":1,"ServerConnections":[{"Address":"10.30.1.72","Port":1}],
            "UdmuxEndpoints":[{"Address":"128.116.13.34","Port":1}]}}"#;
        assert_eq!(ask(200, udmux), Ok(Ipv4Addr::new(128, 116, 13, 34)));
        let other = r#"{"status":2,"joinScript":{"MachineAddress":"3.4.5.6","UdmuxEndpoints":[]}}"#;
        assert_eq!(ask(200, other), Ok(Ipv4Addr::new(3, 4, 5, 6)));
        let full = r#"{"status":22,"message":"The game is full","joinScript":null,"authenticationTicket":"secret"}"#;
        assert_eq!(ask(200, full), Err(NoAddress::NoRoom("status 22: The game is full".into())));
        assert_eq!(has_room("10", "job", "c"), Some(false));
        let other = r#"{"status":12,"message":"Not allowed"}"#;
        assert_eq!(ask(200, other), Err(NoAddress::Refused("status 12: Not allowed".into())));
        assert_eq!(has_room("10", "job", "c"), None);
        assert_eq!(ask(401, ""), Err(NoAddress::SignedOut));
        assert_eq!(ask(429, ""), Err(NoAddress::Limited));
        assert_eq!(ask(503, ""), Err(NoAddress::Refused("HTTP 503".into())));
        set(move |request| {
            let has_token = request.headers.iter().any(|(name, value)| *name == "X-CSRF-TOKEN" && value == "t");
            if has_token { reply(200, udmux) } else { reply_with(403, "x-csrf-token", "t") }
        });
        assert!(address_of("10", "job", "c").is_ok());
        assert_eq!(has_room("10", "job", "c"), Some(true));
    }
}
