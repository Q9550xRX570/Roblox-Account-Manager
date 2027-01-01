//! Finds the public server that answers this computer the fastest.

use std::cmp::Reverse;
use std::net::Ipv4Addr;

use super::server_ping::{self, Pings, Time};
use crate::core::{Failure, Outcome, Settings, Stop};
use crate::roblox::servers::{self, NoAddress, PAUSE, Server};
use crate::say;

/// How many servers are compared at most. Roblox is asked once for each.
pub const MOST: &str = "nearest_servers";
pub const MOST_DEFAULT: i64 = 20;
pub const MOST_RANGE: std::ops::RangeInclusive<i64> = 5..=50;
/// A server with this ping in milliseconds is taken at once.
pub const ENOUGH: &str = "nearest_good_ping";
pub const ENOUGH_DEFAULT: i64 = 50;
pub const ENOUGH_RANGE: std::ops::RangeInclusive<i64> = 5..=300;

/// Which servers are compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefer {
    /// The ones with the fewest players.
    Few,
    /// The fullest ones with room. Among those with nearly the same ping the fullest wins.
    Full,
}

impl Prefer {
    pub const SETTING: &str = "nearest_prefers";
    pub const ALL: [Self; 2] = [Self::Few, Self::Full];

    pub fn load(settings: &Settings) -> Self {
        let saved = settings.text(Self::SETTING);
        Self::ALL.into_iter().find(|prefer| prefer.key() == saved).unwrap_or(Self::Few)
    }

    /// How it is saved.
    pub fn key(self) -> &'static str {
        match self {
            Self::Few => "few_players",
            Self::Full => "full",
        }
    }
}

/// Nobody notices a difference of so many milliseconds, a fuller server is better then.
const SAME_PING: u32 = 10;
/// How many pages of the list are read for a full server. Roblox does not like many questions.
const PAGES: usize = 3;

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

/// A single account would rather have a second free place, the last one is often gone before Roblox has started.
fn has_spare(server: &Server, accounts: i64) -> bool {
    accounts > 1 || server.has_room_for(2)
}

/// The fullest servers with room for all accounts, the best first. Nothing when it was stopped.
fn fullest(place_id: &str, accounts: i64, without: &[String], stop: &Stop) -> Outcome<Option<Vec<Server>>> {
    let fits = |server: &Server| server.has_room_for(accounts) && !without.contains(&server.job_id);
    let mut found: Vec<Server> = Vec::new();
    let mut from = None;
    for page in 1..=PAGES {
        if page > 1 && stop.wait(PAUSE) || stop.is_stopped() {
            return Ok(None);
        }
        let answer = match servers::fullest(place_id, from.as_deref()) {
            Ok(answer) => answer,
            // What is there already is enough to go on.
            Err(_) if !found.is_empty() => break,
            Err(failure) => return Err(failure),
        };
        for server in answer.servers.into_iter().filter(fits) {
            // The list can move between two questions.
            if found.iter().all(|known| known.job_id != server.job_id) {
                found.push(server);
            }
        }
        // For a second free place one more page is enough.
        if found.iter().any(|server| has_spare(server, accounts)) || !found.is_empty() && page > 1 {
            break;
        }
        if answer.next.is_none() {
            break;
        }
        from = answer.next;
        if page == 1 && found.is_empty() {
            // Many accounts only fit into servers from the other end of the list. Of those only the ones count that are
            // full with all accounts, or nearly. Otherwise there are fuller ones in between that nobody has seen.
            if stop.wait(PAUSE) {
                return Ok(None);
            }
            let mut others = servers::emptiest(place_id)?;
            others.retain(|server| fits(server) && server.playing + accounts + 1 >= server.most);
            if !others.is_empty() {
                found = others;
                break;
            }
        }
    }
    found.sort_by_key(|server| rank(server, accounts));
    Ok(Some(found))
}

/// The lowest is the best one for [`Prefer::Full`].
fn rank(server: &Server, accounts: i64) -> (bool, Reverse<i64>) {
    (!has_spare(server, accounts), Reverse(server.playing))
}

/// Which of the measured servers is the best.
fn best_of(measured: &[(u32, &Server)], prefer: Prefer, accounts: i64) -> Option<usize> {
    let pings = measured.iter().map(|(ping, _)| *ping).enumerate();
    let (first, lowest) = pings.min_by_key(|(_, ping)| *ping)?;
    if prefer == Prefer::Few {
        return Some(first);
    }
    let near = measured.iter().enumerate().filter(|(_, (ping, _))| *ping <= lowest + SAME_PING);
    near.min_by_key(|(_, (ping, server))| (rank(server, accounts), *ping)).map(|(index, _)| index)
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
    let prefer = Prefer::load(settings);
    let stopped = || {
        say!("[INFO] Lowest ping: stopped by the user.");
        Ok(None)
    };
    let open = match prefer {
        Prefer::Few => {
            let mut open = servers::emptiest(place_id)?;
            open.retain(|server| server.has_room_for(accounts) && !without.contains(&server.job_id));
            open
        }
        Prefer::Full => match fullest(place_id, accounts, without, stop)? {
            Some(open) => open,
            None => return stopped(),
        },
    };
    if open.is_empty() {
        let text = if prefer == Prefer::Full && accounts > 1 {
            format!(
                "No full server with room for {accounts} accounts was found. Nothing was launched.\n\nChoose \"Few Players\" \
                 in Settings > Roblox > Servers, or select fewer accounts."
            )
        } else {
            format!("No public server of this game has room for {accounts} account(s).")
        };
        return Err(Failure::new("NO_JOINABLE_SERVER", "No Available Server", &text).retryable());
    }
    let kind = if prefer == Prefer::Full { "of the fullest" } else { "of the emptiest" };
    say!("[INFO] Lowest ping: comparing up to {} of {} servers with room, {kind}.", most.min(open.len()), open.len());

    let mut measured: Vec<(u32, &Server)> = Vec::new();
    let (mut asked, mut places) = (0, 0);
    // Servers without an address and places without an answer, one after the other.
    let (mut refused, mut silent) = (0, 0);
    // Servers that are full by now.
    let mut full = 0;
    let mut reason = String::new();
    for server in open.iter().take(most) {
        if asked > 0 && stop.wait(PAUSE) || stop.is_stopped() {
            return stopped();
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
                if measured.is_empty() {
                    let text = "Roblox wants fewer requests right now. Wait a minute and try again.";
                    return Err(Failure::new("RATE_LIMITED", "Roblox Rate Limit", text).retryable());
                }
                break;
            }
            Err(problem @ (NoAddress::NoRoom(_) | NoAddress::Refused(_))) => {
                let (NoAddress::NoRoom(text) | NoAddress::Refused(text)) = &problem else { unreachable!() };
                if reason != *text {
                    say!("[INFO] Lowest ping: a server was left out, {text}.");
                }
                reason.clone_from(text);
                // Full servers lose their last place all the time, the next one can still have it.
                if prefer == Prefer::Full && matches!(problem, NoAddress::NoRoom(_)) {
                    full += 1;
                    continue;
                }
                refused += 1;
                if refused == GIVE_UP && measured.is_empty() {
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
            if silent == GIVE_UP && measured.is_empty() {
                break;
            }
            continue;
        };
        measured.push((ping, server));
        if ping <= enough {
            break;
        }
    }
    if measured.is_empty() && full < asked {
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
    }
    let last = measured.last().map(|(_, server)| *server);
    while let Some(index) = best_of(&measured, prefer, accounts) {
        let (ping, server) = measured.remove(index);
        // Measuring takes a while. A full server can have lost its place since then, unless it was asked just now.
        if prefer == Prefer::Full && last != Some(server) {
            if stop.wait(PAUSE) {
                return stopped();
            }
            if servers::has_room(place_id, &server.job_id, cookie) == Some(false) {
                say!("[INFO] Lowest ping: a server with {ping} ms is full by now.");
                continue;
            }
        }
        let players = format!("{}/{} players", server.playing, server.most);
        say!("[INFO] Lowest ping: {ping} ms, {players}. Compared {asked} servers in {places} new places.");
        return Ok(Some(server.job_id.clone()));
    }
    let text = "The servers were full before they could be joined. Nothing was launched. Try again.";
    Err(Failure::new("NO_JOINABLE_SERVER", "No Available Server", text).detail(reason).retryable())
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

    /// Pages of full servers as players and how many, and the players of the emptiest ones. All of them have nine places.
    fn pages(full: &[&[(i64, usize)]], empty: i64) -> Rc<RefCell<Vec<&'static str>>> {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (list, full) = (asked.clone(), full.iter().map(|page| page.to_vec()).collect::<Vec<_>>());
        set(move |request| {
            let (name, page, servers) = if request.url.contains("sortOrder=Asc") {
                ("empty", full.len(), vec![(empty, 2)])
            } else {
                let page = request.url.split_once("cursor=").map_or(0, |(_, rest)| rest[..1].parse().unwrap());
                ("full", page, full[page].clone())
            };
            list.borrow_mut().push(name);
            let servers = servers.into_iter().flat_map(|(playing, count)| vec![playing; count]).enumerate();
            let data = servers.map(|(index, playing)| {
                let id = format!("{name}{page}.{index}");
                serde_json::json!({"id": id, "playing": playing, "maxPlayers": 9})
            });
            let next = (page + 1 < full.len()).then(|| (page + 1).to_string());
            reply(200, &serde_json::json!({"data": data.collect::<Vec<_>>(), "nextPageCursor": next}).to_string())
        });
        asked
    }

    #[test]
    fn full_servers_with_room_for_all_are_looked_for() {
        let players = |accounts| -> Vec<i64> {
            let found = fullest("10", accounts, &["full0.0".to_owned()], &Stop::new()).unwrap().unwrap();
            found.iter().map(|server| server.playing).collect()
        };
        // One account would rather have a second free place, and looks at one more page for it.
        let asked = pages(&[&[(8, 2)], &[(8, 1), (7, 1)], &[(6, 1)]], 1);
        assert_eq!(players(1), [7, 8, 8], "the first one was tried already");
        assert_eq!(asked.borrow().len(), 2);
        let asked = pages(&[&[(8, 2)], &[(8, 1)], &[(7, 1)]], 1);
        assert_eq!(players(1), [8, 8]);
        assert_eq!(asked.borrow().len(), 2);
        // Seven accounts fill a server with two players, so nothing fuller can be missed.
        let asked = pages(&[&[(8, 2)], &[(8, 1)], &[(7, 1)]], 2);
        assert_eq!(players(7), [2, 2]);
        assert_eq!(*asked.borrow(), ["full", "empty"]);
        // For three accounts that server is not a full one.
        assert!(players(3).is_empty());
        assert_eq!(asked.borrow()[2..], ["full", "empty", "full", "full"]);
        pages(&[&[(8, 2)], &[(6, 1), (5, 1)]], 2);
        assert_eq!(players(3), [6, 5]);
        let stop = Stop::new();
        stop.stop();
        assert!(fullest("10", 1, &[], &stop).unwrap().is_none());
    }

    #[test]
    fn a_fuller_server_wins_when_the_ping_is_nearly_the_same() {
        let server = |playing| Server { job_id: String::new(), playing, most: 9 };
        let servers = [server(5), server(7), server(7), server(8), server(6)];
        let best = |pings: [u32; 5], prefer, accounts| {
            let measured: Vec<_> = pings.into_iter().zip(&servers).collect();
            best_of(&measured, prefer, accounts).unwrap()
        };
        assert_eq!(best([28, 36, 34, 30, 31], Prefer::Few, 1), 0);
        assert_eq!(best([28, 36, 34, 30, 31], Prefer::Full, 1), 2, "the last free place is only the second choice");
        assert_eq!(best([28, 120, 120, 120, 39], Prefer::Full, 1), 0, "a fuller one that is far away helps nobody");
        assert_eq!(best([99, 99, 99, 20, 99], Prefer::Full, 1), 3);
        assert_eq!(best_of(&[], Prefer::Full, 1), None);
    }

    #[test]
    fn a_full_server_is_asked_again_before_it_is_joined() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let settings = Settings::new(folder.path());
        settings.save(Prefer::SETTING, Prefer::Full.key()).unwrap();
        for (place, time) in [(1, 130), (2, 70), (3, 75)] {
            world.answer_ping(Ipv4Addr::new(128, 116, place, 33), time);
        }
        let find = |accounts| find(&settings, &Pings::default(), "10", "c", accounts, &[], &Stop::new());
        let servers = [("far", 7, Some(1)), ("near", 7, Some(2)), ("next", 6, Some(3)), ("last", 5, Some(1))];
        let asked = play(&servers);
        assert_eq!(find(1).unwrap().as_deref(), Some("near"));
        assert_eq!(*asked.borrow(), ["far", "near", "next", "last", "near"]);
        // Full ones do not end the search, and somebody else can take the last place while the others are measured.
        for rounds in [1, 0] {
            let count = std::cell::Cell::new(0);
            set(move |request| {
                if request.url.contains("/servers/Public") {
                    let gone = (0..7).map(|index| (format!("gone{index}"), 7));
                    let data = gone.chain([("near".into(), 7), ("next".into(), 6), ("last".into(), 5)]);
                    let data =
                        data.map(|(id, playing)| serde_json::json!({"id": id, "playing": playing, "maxPlayers": 9}));
                    return reply(200, &serde_json::json!({"data": data.collect::<Vec<_>>()}).to_string());
                }
                let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
                let id = body["gameId"].as_str().unwrap();
                let place = match id {
                    "near" if count.replace(count.get() + 1) < rounds => 2,
                    "next" => 3,
                    "last" => 1,
                    _ => return reply(200, r#"{"status":22,"message":"The game is full"}"#),
                };
                let script = serde_json::json!({"MachineAddress": format!("128.116.{place}.33")});
                reply(200, &serde_json::json!({"status": 2, "joinScript": script}).to_string())
            });
            assert_eq!(find(1).unwrap().as_deref(), Some("next"));
        }
        set(|request| match request.url.contains("/servers/Public") {
            true => reply(200, r#"{"data":[{"id":"a","playing":8,"maxPlayers":9}]}"#),
            false => reply(200, r#"{"status":22,"message":"The game is full"}"#),
        });
        assert_eq!(find(1).unwrap_err().code, "NO_JOINABLE_SERVER");
        assert!(find(2).unwrap_err().message.contains("2 accounts"));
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
