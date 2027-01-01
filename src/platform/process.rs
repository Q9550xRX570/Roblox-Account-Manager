//! Running programs.

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

#[cfg(test)]
pub use super::fake::{
    command_line, description, file_users, kill_process, open_link, processes, start_program, trim_memory,
};
#[cfg(not(test))]
pub use super::system::{
    command_line, description, file_users, kill_process, open_link, processes, start_program, trim_memory,
};
use crate::core::{Failure, Outcome};

pub const CLIENT: &str = "RobloxPlayerBeta.exe";

/// One run of a program. IDs are used again, together with the start time they are unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity {
    pub pid: u32,
    /// When the program was started, in units of 100 nanoseconds since 1601.
    pub created: u64,
}

impl Identity {
    /// Start time in seconds since 1970.
    pub fn started(&self) -> f64 {
        self.created as f64 / 1e7 - 11_644_473_600.0
    }
}

/// A program at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    pub identity: Identity,
    /// Used memory in bytes.
    pub memory: u64,
    /// Processor time since the start, in units of 100 nanoseconds.
    pub time: u64,
}

/// The running Roblox clients by their process ID.
pub fn roblox_clients() -> BTreeMap<u32, Identity> {
    processes(&[CLIENT]).into_iter().map(|running| (running.identity.pid, running.identity)).collect()
}

/// Whether a program that a client has started ends with it. Others are for the user, like a browser that a link has
/// opened.
pub fn ends_with_client(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("roblox") || name == "msedgewebview2.exe"
}

pub fn roblox_is_running() -> bool {
    !roblox_clients().is_empty()
}

/// Ends every Roblox client. Returns what to tell the user.
pub fn close_roblox() -> Outcome<String> {
    let clients = roblox_clients();
    if clients.is_empty() {
        return Ok("No Roblox processes were found.".into());
    }
    let mut problems = BTreeMap::new();
    for pid in clients.keys() {
        if let Err(problem) = kill_process(*pid) {
            problems.insert(*pid, problem);
        }
    }
    let mut remaining = BTreeMap::new();
    for attempt in 0..12 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(250));
        }
        remaining = roblox_clients();
        if remaining.is_empty() {
            break;
        }
    }
    let closed = clients.values().filter(|client| remaining.get(&client.pid) != Some(client)).count();
    if remaining.is_empty() {
        return Ok(format!("Closed {closed} Roblox process(es)."));
    }
    let mut lines: Vec<String> = remaining.keys().map(|pid| format!("Remaining PID: {pid}")).collect();
    lines.extend(problems.iter().map(|(pid, problem)| format!("PID {pid}: {problem}")));
    Err(Failure::new(
        "ROBLOX_PROCESS_KILL_FAILED",
        "Some Roblox Processes Could Not Be Closed",
        format!("Closed {closed} of {} Roblox process(es).", clients.len()),
    )
    .detail(lines.join("\n"))
    .retryable())
}
