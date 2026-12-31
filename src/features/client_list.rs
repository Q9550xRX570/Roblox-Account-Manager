//! The open Roblox clients with everything the Clients page shows.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::activity::{names_by_id, processor_share};
use super::clients::{self, Owners};
use crate::accounts::store::AccountStore;
use crate::platform::process::{self, Identity};

#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub identity: Identity,
    /// Empty when nobody knows who plays.
    pub user_id: String,
    /// Empty for users who are not saved.
    pub username: String,
    pub memory_mb: f64,
    pub cpu_percent: f64,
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
    /// Processor time of the last look.
    before: Mutex<HashMap<Identity, (Instant, u64)>>,
}

impl ClientList {
    pub fn new(store: Arc<AccountStore>, owners: Arc<Owners>) -> Self {
        Self { store, owners, before: Mutex::default() }
    }

    /// Oldest first.
    pub fn look(&self) -> Vec<Client> {
        let running = clients::running();
        let names = names_by_id(&self.store);
        let owners = self.owners.of(&running);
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
            }
        });
        let list = list.collect();
        *before = running.iter().map(|client| (client.identity, (now, client.time))).collect();
        list
    }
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
        let clients = ClientList::new(store.clone(), Arc::new(Owners::new(store))).look();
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
