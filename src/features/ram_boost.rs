//! Lets Windows take back memory that Roblox does not use right now.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use crate::core::{Settings, Stop, StopGuard};
use crate::platform::process::{self, CLIENT};
use crate::say;

const PAUSE: Duration = Duration::from_secs(15);

pub struct RamBoost {
    settings: Settings,
    /// Ends the thread that watches.
    running: Mutex<Option<StopGuard>>,
}

impl RamBoost {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            running: Mutex::default(),
        }
    }

    pub fn start(self: &Arc<Self>) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if running.is_some() {
            return;
        }
        let stop = Stop::new();
        *running = Some(StopGuard(stop.clone()));
        let boost = self.clone();
        let work = move || {
            loop {
                boost.trim();
                if stop.wait(PAUSE) {
                    return say!("[INFO] RAM boost stopped");
                }
            }
        };
        match thread::Builder::new().name("ram-boost".into()).spawn(work) {
            Ok(_) => say!("[INFO] RAM boost started"),
            Err(error) => say!("[ERROR] RAM boost could not start: {error}"),
        }
    }

    pub fn stop(&self) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    /// Reduces the memory of every client that uses more than the limit.
    fn trim(&self) {
        let limit = self
            .settings
            .integer("optimize_roblox_ram_limit_mb", 750, 100..=8192) as u64;
        for client in process::processes(&[CLIENT]) {
            let (pid, used) = (client.identity.pid, client.memory >> 20);
            if used >= limit && process::trim_memory(pid) {
                say!("[INFO] Trimmed RAM for Roblox PID {pid} ({used} MB)");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::fake::World;

    #[test]
    fn only_clients_above_the_limit_are_trimmed() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let settings = Settings::new(folder.path());
        let boost = RamBoost::new(settings.clone());
        world.start(1, 10.0, "");
        world.start(2, 20.0, "");
        world.work(1, 749, 0.0);
        world.work(2, 1000, 0.0);
        let memory = || {
            process::processes(&[CLIENT])
                .iter()
                .map(|client| client.memory >> 20)
                .collect::<Vec<_>>()
        };
        boost.trim();
        assert_eq!(memory(), [749, 500]);
        settings.save("optimize_roblox_ram_limit_mb", 600).unwrap();
        boost.trim();
        assert_eq!(memory(), [374, 500]);
    }
}
