//! Shows which accounts play right now and how much their clients use.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::clients::{self, Owners};
use crate::accounts::store::AccountStore;
use crate::core::{Stop, StopGuard};
use crate::platform::process::{Identity, Running};
use crate::say;

const PAUSE: Duration = Duration::from_secs(5);

/// What the clients of one account use together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub ram_mb: f64,
    /// Share of the whole processor.
    pub cpu_percent: f64,
}

pub struct ActivityMonitor {
    store: Arc<AccountStore>,
    owners: Arc<Owners>,
    /// Ends the thread that watches.
    running: Mutex<Option<StopGuard>>,
}

/// Names of the accounts by user ID.
pub fn names_by_id(store: &AccountStore) -> HashMap<String, String> {
    let accounts = store
        .accounts()
        .into_iter()
        .filter(|account| !account.user_id.is_empty());
    accounts
        .map(|account| (account.user_id, account.username))
        .collect()
}

impl ActivityMonitor {
    pub fn new(store: Arc<AccountStore>, owners: Arc<Owners>) -> Self {
        Self {
            store,
            owners,
            running: Mutex::default(),
        }
    }

    /// Watches in the background until [`Self::stop`]. `update` gets the accounts that play.
    pub fn start(self: &Arc<Self>, update: impl Fn(HashMap<String, Usage>) + Send + 'static) {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if running.is_some() {
            return;
        }
        let stop = Stop::new();
        *running = Some(StopGuard(stop.clone()));
        let monitor = self.clone();
        let work = move || {
            let mut before = HashMap::new();
            loop {
                let usage = monitor.scan(&mut before, &clients::recent(), Instant::now());
                if stop.is_stopped() {
                    return;
                }
                update(usage);
                if stop.wait(PAUSE) {
                    return;
                }
            }
        };
        match thread::Builder::new().name("activity".into()).spawn(work) {
            Ok(_) => say!("[INFO] Account Activity Monitor started."),
            Err(error) => say!("[ERROR] Account Activity Monitor could not start: {error}"),
        }
    }

    pub fn stop(&self) {
        if self
            .running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
            .is_some()
        {
            say!("[INFO] Account Activity Monitor stopped.");
        }
    }

    /// `before` keeps the processor times, only the difference to the last scan counts.
    fn scan(
        &self,
        before: &mut HashMap<Identity, (Instant, u64)>,
        clients: &[Running],
        now: Instant,
    ) -> HashMap<String, Usage> {
        let processors = thread::available_parallelism().map_or(1.0, |count| count.get() as f64);
        let names = names_by_id(&self.store);
        let owners = self.owners.of(clients);
        let mut result: HashMap<String, Usage> = HashMap::new();
        let mut times = HashMap::new();
        for client in clients {
            times.insert(client.identity, (now, client.time));
            let Some(name) = owners
                .get(&client.identity.pid)
                .and_then(|id| names.get(id))
            else {
                continue;
            };
            let usage = result.entry(name.clone()).or_default();
            usage.ram_mb += client.memory as f64 / 1024.0 / 1024.0;
            if let Some((then, time)) = before.get(&client.identity) {
                let passed = now.duration_since(*then).as_secs_f64();
                let used = client.time.saturating_sub(*time) as f64 / 1e7;
                if passed > 0.0 {
                    usage.cpu_percent =
                        (usage.cpu_percent + used / passed / processors * 100.0).min(100.0);
                }
            }
        }
        *before = times;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::fake;
    use serde_json::json;

    #[test]
    fn usage_is_added_up_for_each_account() {
        let folder = tempfile::tempdir().unwrap();
        let world = fake::World::new(folder.path());
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        for (name, id) in [("A", "11"), ("B", "22")] {
            store
                .insert(
                    name,
                    json!({"user_id": id}).as_object().unwrap().clone(),
                    false,
                )
                .unwrap();
        }
        for (pid, user, start) in [
            (1, 11, 100.0),
            (2, 11, 200.0),
            (3, 22, 300.0),
            (4, 99, 400.0),
        ] {
            world.start(pid, start, "");
            world.log(start as i64 + 1, "log", &format!("userid:{user},"));
            world.work(pid, 100 * u64::from(pid), 0.0);
        }
        let monitor = ActivityMonitor::new(store.clone(), Arc::new(Owners::new(store)));
        let mut before = HashMap::new();
        let start = Instant::now();
        let usage = monitor.scan(&mut before, &clients::running(), start);
        let expected = [("A", 300.0), ("B", 300.0)].map(|(name, ram_mb)| {
            (
                name.to_owned(),
                Usage {
                    ram_mb,
                    cpu_percent: 0.0,
                },
            )
        });
        assert_eq!(usage, HashMap::from(expected));
        world.work(3, 300, 1.0);
        let usage = monitor.scan(
            &mut before,
            &clients::running(),
            start + Duration::from_secs(4),
        );
        let processors = thread::available_parallelism().unwrap().get() as f64;
        assert!((usage["B"].cpu_percent - 25.0 / processors).abs() < 1e-6);
        assert_eq!(usage["A"].cpu_percent, 0.0);
    }
}
