//! The open Roblox clients with everything the Clients page shows.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::activity::{names_by_id, processor_share};
use super::clients::{self, Owners};
use super::launching::Scheduled;
use super::server_ping::{self, Pings};
use crate::accounts::store::AccountStore;
use crate::core::Settings;
use crate::platform::graphics::{self, GraphicsMeter};
use crate::platform::process::{self, Identity};

/// Whether the memory of the graphics card is measured.
pub const GRAPHICS_SHOWN: &str = "show_client_graphics_memory";

#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub identity: Identity,
    /// Empty when nobody knows who plays.
    pub user_id: String,
    /// Empty for users who are not saved.
    pub username: String,
    pub memory_mb: f64,
    pub cpu_percent: f64,
    /// Memory of the graphics card, when it is known and wanted.
    pub graphics_mb: Option<f64>,
    /// Milliseconds to the server, when they are known and wanted.
    pub ping: Option<u32>,
}

impl Client {
    pub fn name(&self) -> String {
        match (self.username.as_str(), self.user_id.as_str()) {
            ("", "") => "Unknown account".into(),
            ("", id) => format!("User {id}"),
            (name, _) => name.into(),
        }
    }

    /// For example `2 h 5 min`.
    pub fn open_for(&self, now: SystemTime) -> String {
        let now = now.duration_since(UNIX_EPOCH).map_or(0.0, |time| time.as_secs_f64());
        let minutes = ((now - self.identity.started()) / 60.0).max(0.0) as u64;
        match (minutes / 60, minutes % 60) {
            (0, 0) => "just started".into(),
            (0, minutes) => format!("{minutes} min"),
            (hours, minutes) => format!("{hours} h {minutes} min"),
        }
    }
}

pub struct ClientList {
    store: Arc<AccountStore>,
    owners: Arc<Owners>,
    settings: Settings,
    pings: Arc<Pings>,
    /// Processor time of the last look.
    before: Mutex<HashMap<Identity, (Instant, u64)>>,
    /// Opened at the first look. The inner one is missing when Windows cannot measure it, then nobody tries again.
    meter: Mutex<Option<Option<GraphicsMeter>>>,
}

impl ClientList {
    pub fn new(store: Arc<AccountStore>, owners: Arc<Owners>, settings: Settings, pings: Arc<Pings>) -> Self {
        Self { store, owners, settings, pings, before: Mutex::default(), meter: Mutex::default() }
    }

    /// Bytes on the graphics card, by program.
    fn graphics(&self) -> HashMap<u32, u64> {
        let mut meter = self.meter.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !self.settings.flag(GRAPHICS_SHOWN, true) {
            *meter = None;
            return HashMap::new();
        }
        let meter = meter.get_or_insert_with(GraphicsMeter::open);
        meter.as_mut().map(|meter| graphics::by_program(meter.read())).unwrap_or_default()
    }

    /// Oldest first.
    pub fn look(&self) -> Vec<Client> {
        let running = clients::running();
        let names = names_by_id(&self.store);
        let owners = self.owners.of(&running);
        let identities: Vec<Identity> = running.iter().map(|client| client.identity).collect();
        let shows_ping = self.settings.flag(server_ping::SHOWN, true);
        let pings = if shows_ping { self.pings.of_clients(&identities) } else { HashMap::new() };
        // Without a client there is nothing to measure.
        let graphics = if running.is_empty() { HashMap::new() } else { self.graphics() };
        let now = Instant::now();
        let mut before = self.before.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let list = running.iter().map(|client| {
            let user_id = owners.get(&client.identity.pid).cloned().unwrap_or_default();
            Client {
                identity: client.identity,
                username: names.get(&user_id).cloned().unwrap_or_default(),
                user_id,
                memory_mb: client.memory as f64 / 1024.0 / 1024.0,
                cpu_percent: before
                    .get(&client.identity)
                    .map_or(0.0, |last| processor_share(*last, (now, client.time))),
                graphics_mb: graphics.get(&client.identity.pid).map(|bytes| *bytes as f64 / 1024.0 / 1024.0),
                ping: pings.get(&client.identity).copied(),
            }
        });
        let list = list.collect();
        *before = running.iter().map(|client| (client.identity, (now, client.time))).collect();
        list
    }
}

/// The clients of one launch. Their number tells it, without one the first client after the launch is taken.
pub fn started_by(owners: &Owners, launch: &Scheduled) -> Vec<Identity> {
    /// A client without a number starts at most this many seconds after it was launched.
    const START: f64 = 120.0;
    let running: Vec<Identity> = clients::running().iter().map(|client| client.identity).collect();
    let trackers: Vec<Option<String>> = running.iter().map(|client| clients::tracker(client.pid)).collect();
    let numbered = running.iter().zip(&trackers).filter(|(_, tracker)| tracker.as_ref() == Some(&launch.tracker));
    let numbered: Vec<Identity> = numbered.map(|(client, _)| *client).collect();
    if !numbered.is_empty() || launch.user_id.is_empty() {
        return numbered;
    }
    let own = owners.clients_of(&launch.user_id);
    let others = running.iter().zip(trackers).filter(|(client, tracker)| {
        let passed = client.started() - launch.time;
        tracker.is_none() && own.contains(client) && (-1.0..=START).contains(&passed)
    });
    others.map(|(client, _)| *client).take(1).collect()
}

/// Closes clients that still run. Returns how many could not be closed.
pub fn close(clients: &[Identity]) -> usize {
    // The number of a client that has ended can belong to another program by now.
    let running = clients.iter().filter(|client| clients::is_running(**client));
    running.filter(|client| process::kill_process(client.pid).is_err()).count()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::platform::fake;

    #[test]
    fn only_the_clients_of_a_launch_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let owners = Owners::new(crate::accounts::store::testing::store(folder.path()));
        let launch = |tracker: &str| Scheduled { user_id: "11".into(), tracker: tracker.into(), time: 1000.0 };
        let first = world.start(1, 1300.0, "roblox-player:1+browsertrackerid:777+x");
        world.start(2, 1001.0, "roblox-player:1+browsertrackerid:888+x");
        // Roblox was updated first, so the client came late. The number is enough.
        assert_eq!(started_by(&owners, &launch("777")), [first]);
        assert!(started_by(&owners, &launch("999")).is_empty(), "the other ones were started by somebody else");
        let third = world.start(3, 1002.0, "");
        world.start(4, 1060.0, "");
        for (time, name) in [(1003, "c"), (1061, "d")] {
            world.log(time, name, "userid:11,");
            world.keep_open(if name == "c" { 3 } else { 4 }, name);
        }
        assert_eq!(started_by(&owners, &launch("999")), [third]);
    }

    #[test]
    fn the_graphics_memory_is_only_measured_when_it_is_wanted() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let store = crate::accounts::store::testing::store(folder.path());
        let settings = Settings::new(folder.path());
        let list = ClientList::new(store.clone(), Arc::new(Owners::new(store)), settings.clone(), Arc::default());
        let look = || list.look().iter().map(|client| client.graphics_mb).collect::<Vec<_>>();
        assert!(look().is_empty());
        assert_eq!(world.measured(), 0, "there is no client");
        world.start(1, 100.0, "");
        world.start(2, 200.0, "");
        world.draw(1, 600);
        world.draw(77, 3000);
        assert_eq!(look(), [Some(600.0), None], "the second one has not drawn yet");
        settings.save(GRAPHICS_SHOWN, false).unwrap();
        assert_eq!(look(), [None, None]);
        assert_eq!(world.measured(), 1);
    }

    #[test]
    fn every_client_is_listed_and_can_be_closed() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        store.insert("A", json!({"user_id": "11"}).as_object().unwrap().clone(), false).unwrap();
        for (pid, user, start) in [(1, 11, 100.0), (2, 99, 4000.0)] {
            world.start(pid, start, "");
            world.log(start as i64 + 1, "log", &format!("userid:{user},"));
            world.work(pid, 100, 0.0);
        }
        world.start(3, 9000.0, "");
        let settings = Settings::new(folder.path());
        let clients = ClientList::new(store.clone(), Arc::new(Owners::new(store)), settings, Arc::default()).look();
        let names: Vec<String> = clients.iter().map(Client::name).collect();
        assert_eq!(names, ["A", "User 99", "Unknown account"]);
        assert_eq!(clients[0].memory_mb, 100.0);
        let after = |seconds: f64| UNIX_EPOCH + std::time::Duration::from_secs_f64(100.0 + seconds);
        for (seconds, text) in [(20.0, "just started"), (300.0, "5 min"), (3700.0, "1 h 1 min")] {
            assert_eq!(clients[0].open_for(after(seconds)), text);
        }

        let another = Identity { created: clients[1].identity.created + 1, ..clients[1].identity };
        assert_eq!(close(&[clients[0].identity, another]), 0);
        let left: Vec<u32> = clients::running().iter().map(|client| client.identity.pid).collect();
        assert_eq!(left, [2, 3]);
    }
}
