//! Finds the public server that answers this computer the fastest.

use std::net::Ipv4Addr;

use super::server_ping::{self, Pings, Time};
use crate::core::{Failure, Outcome, Settings, Stop};
use crate::roblox::servers::{self, NoAddress, PAUSE};
use crate::say;

/// How many servers are compared at most. Roblox is asked once for each.
pub const MOST: &str = "nearest_servers";
pub const MOST_DEFAULT: i64 = 20;
pub const MOST_RANGE: std::ops::RangeInclusive<i64> = 5..=50;
/// A server with this ping in milliseconds is taken at once.
pub const ENOUGH: &str = "nearest_good_ping";
pub const ENOUGH_DEFAULT: i64 = 50;
pub const ENOUGH_RANGE: std::ops::RangeInclusive<i64> = 5..=300;

/// After so many servers in a row that help nobody, the others will not help either.
const GIVE_UP: u32 = 5;

/// An address for the log. The end is left out, it belongs to a single server.
fn place(address: Ipv4Addr) -> String {
    let [a, b, c, _] = address.octets();
    format!("{a}.{b}.{c}.x")
}

/// Tells in the log whether only the servers of the games are silent, or everything from this computer.
fn compare_with_website() {
    let text = match server_ping::website() {
        Some(address) => {
            let (answer, meaning) = match server_ping::echo(address) {
                Ok(ms) => (format!("answers a ping in {ms} ms"), "Pings work from this computer"),
                Err(error) => (format!("does not answer a ping ({error})"), "Nobody knows whether they are blocked"),
            };
            format!("www.roblox.com ({}) {answer}. {meaning}", place(address))
        }
        None => "the address of www.roblox.com was not found".into(),
    };
    say!("[INFO] Lowest ping: to compare, {text}.");
}

/// Returns the Job ID of a server with room for `accounts`, or nothing when it was stopped. The servers in `without` are
/// left out. Without a measured ping it fails, a server that is only near on paper helps nobody.
pub fn find(
    settings: &Settings,
    pings: &Pings,
    place_id: &str,
    cookie: &str,
    accounts: i64,
    without: &[String],
    stop: &Stop,
) -> Outcome<Option<String>> {
    let most = settings.integer(MOST, MOST_DEFAULT, MOST_RANGE) as usize;
    let enough = settings.integer(ENOUGH, ENOUGH_DEFAULT, ENOUGH_RANGE) as u32;
    let mut open = servers::emptiest(place_id)?;
    open.retain(|server| server.has_room_for(accounts) && !without.contains(&server.job_id));
    if open.is_empty() {
        let text = format!("No public server of this game has room for {accounts} account(s).");
        return Err(Failure::new("NO_JOINABLE_SERVER", "No Available Server", &text).retryable());
    }
    say!("[INFO] Lowest ping: comparing up to {} of {} servers with room.", most.min(open.len()), open.len());

    let mut best = None;
    let (mut asked, mut places) = (0, 0);
    // Servers without an address and places without an answer, one after the other.
    let (mut refused, mut silent) = (0, 0);
    let mut reason = String::new();
    for server in open.iter().take(most) {
        if asked > 0 && stop.wait(PAUSE) || stop.is_stopped() {
            say!("[INFO] Lowest ping: stopped by the user.");
            return Ok(None);
        }
        asked += 1;
        let address = match servers::address_of(place_id, &server.job_id, cookie) {
            Ok(address) => address,
            Err(NoAddress::SignedOut) => {
                let text = "Roblox rejected the cookie of the first account. Sign in to it again.";
                return Err(Failure::new("COOKIE_INVALID", "Account Cookie Invalid", text));
            }
            Err(NoAddress::Limited) => {
                say!("[WARNING] Lowest ping: Roblox limits the questions, {asked} servers were asked.");
                if best.is_none() {
                    let text = "Roblox wants fewer requests right now. Wait a minute and try again.";
                    return Err(Failure::new("RATE_LIMITED", "Roblox Rate Limit", text).retryable());
                }
                break;
            }
            Err(NoAddress::NoRoom(text) | NoAddress::Refused(text)) => {
                if reason != text {
                    say!("[INFO] Lowest ping: a server was left out, {text}.");
                }
                (reason, refused) = (text, refused + 1);
                if refused == GIVE_UP && best.is_none() {
                    break;
                }
                continue;
            }
        };
        refused = 0;
        let (ping, is_new) = pings.of(address);
        if is_new {
            places += 1;
            say!("[INFO] Lowest ping: {} {}.", place(address), server_ping::describe(ping));
        }
        let Ok(Time { ms: ping, .. }) = ping else {
            silent += u32::from(is_new);
            if silent == GIVE_UP && best.is_none() {
                break;
            }
            continue;
        };
        if best.is_none_or(|(last, _)| ping < last) {
            best = Some((ping, server));
        }
        if ping <= enough {
            break;
        }
    }
    let Some((ping, server)) = best else {
        say!("[WARNING] Lowest ping: nothing measured. {asked} servers asked, {places} places, {silent} silent.");
        if silent > 0 {
            compare_with_website();
        }
        let text = if silent > 0 {
            "The servers do not answer this computer, so nobody knows which one is the nearest. Nothing was launched. \
             A firewall or a VPN can be the reason."
        } else {
            "Roblox did not say where its servers are, so they could not be compared. Nothing was launched."
        };
        let text = format!("{text}\n\nThe other ways to join work as usual.");
        return Err(Failure::new("SERVER_PING_UNKNOWN", "No Ping Could Be Measured", &text).detail(reason));
    };
    let players = format!("{}/{} players", server.playing, server.most);
    say!("[INFO] Lowest ping: {ping} ms, {players}. Compared {asked} servers in {places} new places.");
    Ok(Some(server.job_id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, set};
    use crate::platform::fake::World;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Servers with their players and the third number of their address. Without one Roblox does not tell it.
    fn play(servers: &[(&'static str, i64, Option<u8>)]) -> Rc<RefCell<Vec<String>>> {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (list, servers) = (asked.clone(), servers.to_vec());
        set(move |request| {
            if request.url.contains("/servers/Public") {
                let data = servers.iter().map(|(id, playing, _)| {
                    // The ping of the list belongs to other people.
                    serde_json::json!({"id": id, "playing": playing, "maxPlayers": 9, "ping": 1})
                });
                return reply(200, &serde_json::json!({"data": data.collect::<Vec<_>>()}).to_string());
            }
            let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
            let id = body["gameId"].as_str().unwrap();
            list.borrow_mut().push(id.to_owned());
            let (.., place) = servers.iter().find(|(known, ..)| *known == id).unwrap();
            let Some(place) = place else { return reply(200, r#"{"status":5,"message":"has ended"}"#) };
            let script = serde_json::json!({"UdmuxEndpoints": [{"Address": format!("128.116.{place}.33")}]});
            reply(200, &serde_json::json!({"status": 2, "joinScript": script}).to_string())
        });
        asked
    }

    #[test]
    fn the_server_with_the_lowest_ping_is_found() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        for (place, time) in [(1, 130), (2, 70), (3, 40), (4, 9)] {
            world.answer_ping(Ipv4Addr::new(128, 116, place, 33), time);
        }
        let settings = Settings::new(folder.path());
        let find = |accounts| find(&settings, &Pings::default(), "10", "c", accounts, &[], &Stop::new());
        let far = ("far", 1, Some(1));
        let asked =
            play(&[far, ("gone", 1, None), ("silent", 1, Some(200)), ("near", 2, Some(2)), ("same", 2, Some(2))]);
        assert_eq!(find(7).unwrap().as_deref(), Some("near"), "the first one of two equal ones");
        assert_eq!(asked.borrow().len(), 5);
        // A server without room is not even asked.
        let asked = play(&[far, ("full", 8, Some(4)), ("near", 2, Some(2))]);
        assert_eq!(find(2).unwrap().as_deref(), Some("near"));
        assert_eq!(*asked.borrow(), ["far", "near"]);
        // 40 ms are enough, so the last one is not asked any more.
        let asked = play(&[far, ("good", 2, Some(3)), ("best", 2, Some(4))]);
        assert_eq!(find(1).unwrap().as_deref(), Some("good"));
        assert_eq!(*asked.borrow(), ["far", "good"]);
        settings.save(ENOUGH, 5).unwrap();
        assert_eq!(find(1).unwrap().as_deref(), Some("best"));
        let pings = Pings::default();
        let other = super::find(&settings, &pings, "10", "c", 1, &["best".to_owned()], &Stop::new());
        assert_eq!(other.unwrap().as_deref(), Some("good"), "a server that was tried already is left out");
    }

    #[test]
    fn servers_that_ignore_pings_are_compared_with_their_web_servers() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        for (place, time) in [(1, 130), (2, 70), (3, 90)] {
            world.answer_knock(Ipv4Addr::new(128, 116, place, 3), time);
        }
        play(&[("far", 1, Some(1)), ("near", 1, Some(2)), ("middle", 1, Some(3)), ("silent", 1, Some(4))]);
        let settings = Settings::new(folder.path());
        let found = find(&settings, &Pings::default(), "10", "c", 1, &[], &Stop::new());
        assert_eq!(found.unwrap().as_deref(), Some("near"));
    }

    #[test]
    fn nothing_is_chosen_without_a_ping() {
        let folder = tempfile::tempdir().unwrap();
        let _world = World::new(folder.path());
        let settings = Settings::new(folder.path());
        let pings = Pings::default();
        let find = |stop: &Stop| find(&settings, &pings, "10", "c", 1, &[], stop);
        let code = |stop: &Stop| find(stop).unwrap_err().code;
        let asked = play(&[("gone", 1, None); 30]);
        let failure = find(&Stop::new()).unwrap_err();
        assert_eq!((failure.code.as_str(), failure.detail.as_str()), ("SERVER_PING_UNKNOWN", "status 5: has ended"));
        assert_eq!(asked.borrow().len(), GIVE_UP as usize);
        let servers: Vec<_> = (0..30).map(|place| ("silent", 1, Some(place))).collect();
        play(&servers);
        assert_eq!(code(&Stop::new()), "SERVER_PING_UNKNOWN");
        play(&[("full", 9, Some(1))]);
        assert_eq!(code(&Stop::new()), "NO_JOINABLE_SERVER");
        for (status, expected) in [(401, "COOKIE_INVALID"), (429, "RATE_LIMITED")] {
            set(move |request| match request.url.contains("/servers/Public") {
                true => reply(200, r#"{"data":[{"id":"a","playing":1,"maxPlayers":9}]}"#),
                false => reply(status, ""),
            });
            assert_eq!(code(&Stop::new()), expected);
        }
        let asked = play(&[("gone", 1, None)]);
        let stop = Stop::new();
        stop.stop();
        assert_eq!(find(&stop).unwrap(), None);
        assert!(asked.borrow().is_empty());
    }
}
