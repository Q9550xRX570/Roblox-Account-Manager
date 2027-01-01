//! How far servers are away, measured from this computer.
//!
//! The list of Roblox has a ping as well, but that one belongs to the people who play there.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use regex_lite::Regex;

use super::clients;
use crate::platform::network::{NO_REPLY, ping};
use crate::platform::process::Identity;
use crate::roblox::servers::is_public;

pub const SHOWN: &str = "show_client_ping";

const LONGEST: Duration = Duration::from_millis(1000);
/// How often a server is asked, the best answer counts.
const TRIES: usize = 3;
/// How long an answer is used.
const FRESH: Duration = Duration::from_secs(30);
/// A log can be long, this much is read at once.
const PIECE: u64 = 8 << 20;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Servers at the same place have the same beginning.
type Place = [u8; 3];

fn place(address: Ipv4Addr) -> Place {
    let [a, b, c, _] = address.octets();
    [a, b, c]
}

/// Milliseconds, or the number Windows has for the reason there are none.
pub type Ping = Result<u32, u32>;

/// How a ping went, for the log.
pub fn describe(ping: Ping) -> String {
    match ping {
        Ok(ping) => format!("answers in {ping} ms"),
        Err(NO_REPLY) => format!("does not answer (no reply within {} ms)", LONGEST.as_millis()),
        Err(error) => format!("does not answer (Windows error {error})"),
    }
}

/// The website of Roblox, to compare with the servers of the games: whether pings work at all from this computer.
pub fn website() -> Option<Ipv4Addr> {
    if cfg!(test) {
        return Some(Ipv4Addr::new(128, 116, 250, 4));
    }
    let addresses = ("www.roblox.com", 443).to_socket_addrs().ok()?;
    addresses.into_iter().find_map(|address| match address.ip() {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    })
}

#[derive(Clone, Copy)]
struct Answer {
    at: Instant,
    /// Nothing as long as nobody knows.
    ping: Option<Ping>,
    /// Somebody asks again right now.
    asking: bool,
}

/// What a log has told up to some place.
struct Reading {
    log: PathBuf,
    position: u64,
    server: Option<Ipv4Addr>,
}

#[derive(Default)]
pub struct Pings {
    answers: Mutex<HashMap<Place, Answer>>,
    logs: Mutex<HashMap<Identity, Reading>>,
}

pub fn measure(address: Ipv4Addr) -> Ping {
    let mut best: Option<Duration> = None;
    let mut reason = NO_REPLY;
    for number in 0..TRIES {
        match ping(address, LONGEST) {
            Ok(time) => best = Some(best.map_or(time, |best| best.min(time))),
            // One message can get lost.
            Err(error) if number > 0 && best.is_none() => return Err(error),
            Err(error) => reason = error,
        }
    }
    best.map(|time| time.as_millis() as u32).ok_or(reason)
}

impl Pings {
    /// The ping of a server, and whether nobody has asked before. Waits for the answer.
    pub fn of(&self, address: Ipv4Addr) -> (Ping, bool) {
        let known = lock(&self.answers).get(&place(address)).filter(|answer| answer.at.elapsed() < FRESH).copied();
        // While somebody else still asks there may be no answer yet, or an old one without a ping.
        if let Some(known) = known.filter(|known| !known.asking || matches!(known.ping, Some(Ok(_))))
            && let Some(ping) = known.ping
        {
            return (ping, false);
        }
        let ping = measure(address);
        lock(&self.answers).insert(place(address), Answer { at: Instant::now(), ping: Some(ping), asking: false });
        (ping, true)
    }

    /// The last answer without waiting, a new one comes later.
    fn last(self: &Arc<Self>, address: Ipv4Addr) -> Option<u32> {
        let mut answers = lock(&self.answers);
        let known = answers.get(&place(address)).copied();
        if known.is_some_and(|known| known.asking || known.at.elapsed() < FRESH) {
            return known?.ping?.ok();
        }
        let ping = known.and_then(|known| known.ping);
        answers.insert(place(address), Answer { at: Instant::now(), ping, asking: true });
        drop(answers);
        let pings = self.clone();
        let work = move || {
            let answer = Answer { ping: Some(measure(address)), at: Instant::now(), asking: false };
            lock(&pings.answers).insert(place(address), answer);
        };
        if thread::Builder::new().name("ping".into()).spawn(work).is_err() {
            lock(&self.answers).remove(&place(address));
        }
        ping?.ok()
    }

    /// Milliseconds to the server each client plays on, as far as they are known.
    pub fn of_clients(self: &Arc<Self>, running: &[Identity]) -> HashMap<Identity, u32> {
        let mut logs = lock(&self.logs);
        logs.retain(|client, _| running.contains(client));
        let mut servers = Vec::new();
        for client in running {
            if !logs.contains_key(client)
                && let Some(log) = clients::log_of(*client)
            {
                logs.insert(*client, Reading { log, position: 0, server: None });
            }
            let Some(reading) = logs.get_mut(client) else { continue };
            reading.go_on();
            servers.extend(reading.server.map(|server| (*client, server)));
        }
        drop(logs);
        servers.into_iter().filter_map(|(client, server)| Some((client, self.last(server)?))).collect()
    }
}

/// The lines of Roblox that name the server, in the log of a client.
static SERVER: LazyLock<Regex> = LazyLock::new(|| {
    let lines = r"(?i)(?:udmux address = |connecting to udmux server |! joining game '[^']*' place \d+ at )";
    Regex::new(&format!(r"{lines}(\d{{1,3}}(?:\.\d{{1,3}}){{3}})")).expect("a valid pattern")
});

impl Reading {
    /// Reads what is new. The last server counts, games can send people to another one.
    fn go_on(&mut self) {
        /// A line can be cut in two at the end.
        const LONGEST_LINE: u64 = 400;
        let mut bytes = Vec::new();
        let read = File::open(&self.log).and_then(|mut file| {
            file.seek(SeekFrom::Start(self.position))?;
            file.take(PIECE).read_to_end(&mut bytes)
        });
        if read.is_err() || bytes.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(&bytes);
        let addresses = SERVER.captures_iter(&text).filter_map(|found| found[1].parse().ok());
        if let Some(server) = addresses.filter(|address| is_public(*address)).last() {
            self.server = Some(server);
        }
        let count = bytes.len() as u64;
        self.position += if count > LONGEST_LINE { count - LONGEST_LINE } else { 0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::fake::World;

    const FAR: Ipv4Addr = Ipv4Addr::new(128, 116, 48, 33);

    #[test]
    fn a_place_is_asked_once() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        world.answer_ping(FAR, 120);
        let pings = Pings::default();
        assert_eq!(pings.of(FAR), (Ok(120), true));
        assert_eq!(pings.of(Ipv4Addr::new(128, 116, 48, 90)), (Ok(120), false));
        assert_eq!(pings.of(Ipv4Addr::new(128, 116, 49, 33)), (Err(NO_REPLY), true), "nobody answers there");
    }

    #[test]
    fn the_log_says_why_there_is_no_ping() {
        assert_eq!(describe(Ok(38)), "answers in 38 ms");
        assert_eq!(describe(Err(NO_REPLY)), "does not answer (no reply within 1000 ms)");
        assert_eq!(describe(Err(1231)), "does not answer (Windows error 1231)");
    }

    #[test]
    fn the_log_of_a_client_tells_its_server() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let near = Ipv4Addr::new(128, 116, 13, 34);
        world.answer_ping(FAR, 120);
        world.answer_ping(near, 9);
        let client = world.start(1, 1000.0, "");
        let pings = Arc::new(Pings::default());
        let ping = || {
            pings.of_clients(&[client]);
            // The answer comes from another thread.
            let start = Instant::now();
            while lock(&pings.answers).values().any(|answer| answer.asking) {
                assert!(start.elapsed() < Duration::from_secs(10));
                thread::sleep(Duration::from_millis(1));
            }
            pings.of_clients(&[client]).get(&client).copied()
        };
        assert_eq!(ping(), None, "there is no log yet");
        // Like in real logs, only the numbers are changed.
        let mut log = "x userid:11,\n2026-06-18T10:00:00.000Z,9.1,abc,6 [FLog::Output] ! Joining game 'id' place 10 at \
                       10.186.14.96\n[FLog::Network] UDMUX Address = 128.116.48.33, Port = 55384 | RCC Server Address = \
                       10.186.14.96, Port = 55384\n"
            .to_owned();
        world.log(1001, "a", &log);
        world.keep_open(1, "a");
        assert_eq!(ping(), Some(120));
        log += &"something else\n".repeat(200);
        log += "[FLog::Output] Connecting to UDMUX server 128.116.13.34:54789, and RCC server 10.30.1.72:54789\n";
        world.log(1001, "a", &log);
        assert_eq!(ping(), Some(9));
    }
}
