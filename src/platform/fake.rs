//! Programs that only exist in tests.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::DateTime;

use crate::platform::process::{Identity, Running};

#[derive(Clone)]
struct Program {
    running: Running,
    line: String,
    description: Option<String>,
    /// Refuses to end.
    stuck: bool,
}

#[derive(Default)]
struct State {
    programs: Vec<Program>,
    logs: Option<PathBuf>,
    ended: Vec<u32>,
    links: Vec<String>,
    /// Opening a link starts a client with this ID, the next one gets the following ID.
    next: Option<u32>,
}

static STATE: Mutex<State> =
    Mutex::new(State { programs: Vec::new(), logs: None, ended: Vec::new(), links: Vec::new(), next: None });
/// Only one test at a time can have programs.
static TURN: Mutex<()> = Mutex::new(());

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct World {
    logs: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

impl World {
    pub fn new(folder: &Path) -> Self {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let logs = folder.join("logs");
        fs::create_dir_all(&logs).unwrap();
        *state() = State { logs: Some(logs.clone()), ..State::default() };
        Self { logs, _turn: turn }
    }

    /// Starts a client, `time` is in seconds since 1970.
    pub fn start(&self, pid: u32, time: f64, line: &str) -> Identity {
        start(pid, time, line)
    }

    pub fn end(&self, pid: u32) {
        state().programs.retain(|program| program.running.identity.pid != pid);
    }

    fn change(&self, pid: u32, change: impl FnOnce(&mut Program)) {
        let mut state = state();
        change(state.programs.iter_mut().find(|program| program.running.identity.pid == pid).unwrap());
    }

    pub fn describe(&self, pid: u32, description: &str) {
        self.change(pid, |program| program.description = Some(description.to_owned()));
    }

    pub fn stick(&self, pid: u32) {
        self.change(pid, |program| program.stuck = true);
    }

    /// Sets the used memory in MB and the processor time in seconds.
    pub fn work(&self, pid: u32, memory: u64, time: f64) {
        self.change(pid, |program| {
            program.running.memory = memory << 20;
            program.running.time = (time * 1e7) as u64;
        });
    }

    pub fn log(&self, time: i64, name: &str, text: &str) {
        let stamp = DateTime::from_timestamp(time, 0).unwrap().format("%Y%m%dT%H%M%SZ");
        fs::write(self.logs.join(format!("0.1_{stamp}_Player_{name}_last.log")), text).unwrap();
    }

    /// From now on Roblox works: opening a link starts a client. The first one gets `pid`.
    pub fn install_roblox(&self, pid: u32) {
        state().next = Some(pid);
    }

    /// The links that were opened, in order.
    pub fn links(&self) -> Vec<String> {
        state().links.clone()
    }

    /// The programs that were ended, in order.
    pub fn ended(&self) -> Vec<u32> {
        state().ended.clone()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        *state() = State::default();
    }
}

/// Also works from the threads a test starts.
pub fn start(pid: u32, time: f64, line: &str) -> Identity {
    let created = ((time + 11_644_473_600.0) * 1e7) as u64;
    let running = Running { identity: Identity { pid, created }, memory: 0, time: 0 };
    let program = Program { running, line: line.to_owned(), description: None, stuck: false };
    state().programs.push(program);
    running.identity
}

pub fn logs() -> Option<PathBuf> {
    state().logs.clone()
}

pub fn processes(_names: &[&str]) -> Vec<Running> {
    state().programs.iter().map(|program| program.running).collect()
}

pub fn command_line(pid: u32) -> Option<String> {
    let state = state();
    state.programs.iter().find(|program| program.running.identity.pid == pid).map(|program| program.line.clone())
}

pub fn description(pid: u32) -> Option<String> {
    let state = state();
    state.programs.iter().find(|program| program.running.identity.pid == pid)?.description.clone()
}

pub fn kill_process(pid: u32) -> Result<(), String> {
    let mut state = state();
    let index = state.programs.iter().position(|program| program.running.identity.pid == pid);
    let index = index.ok_or("There is no such program.")?;
    if state.programs[index].stuck {
        return Err("Access is denied.".into());
    }
    state.programs.remove(index);
    state.ended.push(pid);
    Ok(())
}

pub fn open_link(link: &str) -> io::Result<()> {
    let mut state = state();
    state.links.push(link.to_owned());
    let pid = state.next;
    state.next = pid.map(|pid| pid + 1);
    drop(state);
    if let Some(pid) = pid {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        start(pid, now.as_secs_f64(), link);
    }
    Ok(())
}

pub fn start_program(_program: &Path, arguments: &[&str]) -> io::Result<()> {
    open_link(arguments.last().unwrap_or(&""))
}

pub fn trim_memory(pid: u32) -> bool {
    let mut state = state();
    let program = state.programs.iter_mut().find(|program| program.running.identity.pid == pid);
    program.map(|program| program.running.memory /= 2).is_some()
}
