//! Programs that only exist in tests.

use std::fs;
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::DateTime;

use crate::platform::keys::{Press, Shortcut};
use crate::platform::process::{Identity, Running};
use crate::platform::screen::{Handle, ScreenArea, Window, WindowPlacement};

#[derive(Clone)]
struct Program {
    running: Running,
    line: String,
    description: Option<String>,
    /// Refuses to end.
    stuck: bool,
}

#[derive(Clone)]
struct OpenWindow {
    window: Window,
    position: [i32; 2],
    maximized: bool,
    /// The program does not get smaller than this.
    smallest: [i32; 2],
    /// Does not come to the front.
    shy: bool,
}

#[derive(Default)]
struct State {
    windows: Vec<OpenWindow>,
    front: Option<Handle>,
    inputs: Vec<(Option<Handle>, Press, bool)>,
    file_users: Vec<(PathBuf, u32)>,
    programs: Vec<Program>,
    logs: Option<PathBuf>,
    ended: Vec<u32>,
    links: Vec<String>,
    /// Opening a link starts a client with this ID, the next one gets the following ID.
    next: Option<u32>,
    admin: bool,
    mutexes: Vec<String>,
    locks: Vec<PathBuf>,
    shortcuts: Vec<Shortcut>,
    /// What programs have open: the ID, the value and the description.
    handles: Vec<(u32, String, String)>,
    /// Computers that answer, and after how many milliseconds.
    pings: Vec<(Ipv4Addr, u64)>,
    /// The same for web servers.
    knocks: Vec<(Ipv4Addr, u64)>,
    /// What programs use on the graphics card, in bytes, and how often somebody has measured it.
    graphics: Vec<(String, u64)>,
    measured: usize,
}

static STATE: Mutex<State> = Mutex::new(State {
    windows: Vec::new(),
    front: None,
    inputs: Vec::new(),
    file_users: Vec::new(),
    programs: Vec::new(),
    logs: None,
    ended: Vec::new(),
    links: Vec::new(),
    next: None,
    admin: false,
    mutexes: Vec::new(),
    locks: Vec::new(),
    shortcuts: Vec::new(),
    handles: Vec::new(),
    pings: Vec::new(),
    knocks: Vec::new(),
    graphics: Vec::new(),
    measured: 0,
});
/// Only one test at a time can have programs.
static TURN: Mutex<()> = Mutex::new(());

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct World {
    _turn: MutexGuard<'static, ()>,
}

impl World {
    pub fn new(folder: &Path) -> Self {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let logs = folder.join("logs");
        fs::create_dir_all(&logs).unwrap();
        *state() = State { logs: Some(logs), ..State::default() };
        Self { _turn: turn }
    }

    /// Starts a client, `time` is in seconds since 1970.
    pub fn start(&self, pid: u32, time: f64, line: &str) -> Identity {
        start(pid, time, line)
    }

    pub fn end(&self, pid: u32) {
        let mut state = state();
        state.programs.retain(|program| program.running.identity.pid != pid);
        state.windows.retain(|open| open.window.pid != pid);
    }

    /// Opens a window of 800 x 600 pixels.
    pub fn window(&self, pid: u32, title: &str) -> Handle {
        let mut state = state();
        let handle = Handle(state.windows.len() as isize + 0x100);
        let window =
            Window { handle, pid, title: title.into(), visible: true, owned: false, width: 800, height: 600 };
        let position = [10, 20];
        state.windows.push(OpenWindow { window, position, maximized: false, smallest: [0, 0], shy: false });
        state.front = Some(handle);
        handle
    }

    pub fn smallest(&self, window: Handle, size: [i32; 2]) {
        with(window, |open| open.smallest = size);
    }

    pub fn shy(&self, window: Handle, shy: bool) {
        with(window, |open| open.shy = shy);
    }

    pub fn is_visible(&self, window: Handle) -> bool {
        with(window, |open| open.window.visible).unwrap()
    }

    pub fn is_maximized(&self, window: Handle) -> bool {
        with(window, |open| open.maximized).unwrap()
    }

    /// Left, top, width and height.
    pub fn area(&self, window: Handle) -> [i32; 4] {
        let area = |open: &mut OpenWindow| {
            [open.position[0], open.position[1], open.window.width, open.window.height]
        };
        with(window, area).unwrap()
    }

    /// What was pressed and released, and the window that was in front.
    pub fn inputs(&self) -> Vec<(Option<Handle>, Press, bool)> {
        state().inputs.clone()
    }

    /// Lets a program keep its log open.
    pub fn keep_open(&self, pid: u32, log: &str) {
        keep_open(pid, log);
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

    /// Sets the used memory of the graphics card in MB.
    pub fn draw(&self, pid: u32, memory: u64) {
        state().graphics.push((format!("pid_{pid}_luid_0x0_0x1_phys_0"), memory << 20));
    }

    /// How often the graphics card was measured.
    pub fn measured(&self) -> usize {
        state().measured
    }

    pub fn log(&self, time: i64, name: &str, text: &str) {
        write_log(time, name, text);
    }

    /// From now on Roblox works: opening a link starts a client. The first one gets `pid`.
    pub fn install_roblox(&self, pid: u32) {
        state().next = Some(pid);
    }

    /// The links that were opened, in order.
    pub fn links(&self) -> Vec<String> {
        links()
    }

    pub fn make_admin(&self) {
        state().admin = true;
    }

    /// The names this program has.
    pub fn mutexes(&self) -> Vec<String> {
        state().mutexes.clone()
    }

    /// The key combinations that work in every program.
    pub fn shortcuts(&self) -> Vec<Shortcut> {
        state().shortcuts.clone()
    }

    /// Gives a program an object. The description is what Handle64 shows.
    pub fn hold(&self, pid: u32, value: &str, description: &str) {
        state().handles.push((pid, value.to_owned(), description.to_owned()));
    }

    /// The values of the objects a program has.
    pub fn held(&self, pid: u32) -> Vec<String> {
        let state = state();
        state.handles.iter().filter(|(owner, ..)| *owner == pid).map(|(_, value, _)| value.clone()).collect()
    }

    /// Lets a computer answer after some milliseconds.
    pub fn answer_ping(&self, address: Ipv4Addr, time: u64) {
        state().pings.push((address, time));
    }

    /// Lets a web server accept connections after some milliseconds.
    pub fn answer_knock(&self, address: Ipv4Addr, time: u64) {
        state().knocks.push((address, time));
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

/// Like [`World::links`], for answers that depend on them.
pub fn links() -> Vec<String> {
    state().links.clone()
}

pub fn ping(address: Ipv4Addr, _longest: Duration) -> Result<Duration, u32> {
    let state = state();
    let known = state.pings.iter().find(|(known, _)| *known == address);
    known.map(|(_, time)| Duration::from_millis(*time)).ok_or(super::network::NO_REPLY)
}

pub fn knock(address: Ipv4Addr, _longest: Duration) -> Result<Duration, std::io::ErrorKind> {
    let state = state();
    let known = state.knocks.iter().find(|(known, _)| *known == address);
    known.map(|(_, time)| Duration::from_millis(*time)).ok_or(std::io::ErrorKind::TimedOut)
}

pub fn write_log(time: i64, name: &str, text: &str) {
    let stamp = DateTime::from_timestamp(time, 0).unwrap().format("%Y%m%dT%H%M%SZ");
    fs::write(logs().unwrap().join(format!("0.1_{stamp}_Player_{name}_last.log")), text).unwrap();
}

/// Lets a program keep its log open.
pub fn keep_open(pid: u32, log: &str) {
    let files = fs::read_dir(logs().unwrap()).unwrap().flatten().map(|entry| entry.path());
    let path = files.into_iter().find(|path| path.to_string_lossy().contains(&format!("_{log}_last"))).unwrap();
    state().file_users.push((path, pid));
}

pub fn logs() -> Option<PathBuf> {
    state().logs.clone()
}

pub struct GraphicsMeter;

impl GraphicsMeter {
    pub fn open() -> Option<Self> {
        Some(Self)
    }

    pub fn read(&mut self) -> Vec<(String, u64)> {
        let mut state = state();
        state.measured += 1;
        state.graphics.clone()
    }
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

pub fn file_users(path: &Path) -> Vec<u32> {
    state().file_users.iter().filter(|(used, _)| used == path).map(|(_, pid)| *pid).collect()
}

fn with<T>(window: Handle, change: impl FnOnce(&mut OpenWindow) -> T) -> Option<T> {
    let mut state = state();
    state.windows.iter_mut().find(|open| open.window.handle == window).map(change)
}

pub fn windows_of(pids: &[u32]) -> Vec<Window> {
    let state = state();
    state.windows.iter().filter(|open| pids.contains(&open.window.pid)).map(|open| open.window.clone()).collect()
}

pub fn title_of(window: Handle) -> String {
    with(window, |open| open.window.title.clone()).unwrap_or_default()
}

pub fn window_exists(window: Handle) -> bool {
    with(window, |_| ()).is_some()
}

pub fn hide_window(window: Handle) {
    conceal_window(window);
}

pub fn show_window(window: Handle) {
    with(window, |open| open.window.visible = true);
}

pub fn conceal_window(window: Handle) {
    with(window, |open| open.window.visible = false);
}

pub fn maximize_window(window: Handle) {
    with(window, |open| (open.window.visible, open.maximized) = (true, true));
}

pub fn restore_size(window: Handle) {
    with(window, |open| open.maximized = false);
}

pub fn round_corners(_window: Handle) {}

pub fn placement_of(window: Handle) -> Option<WindowPlacement> {
    with(window, |open| WindowPlacement { show: u32::from(open.maximized), ..Default::default() })
}

pub fn place_window(window: Handle, placement: &WindowPlacement) {
    with(window, |open| (open.window.visible, open.maximized) = (true, placement.show == 1));
}

pub fn foreground_window() -> Option<Handle> {
    state().front
}

pub fn focus_window(window: Handle) -> bool {
    let works = with(window, |open| !open.shy).unwrap_or(false);
    if works {
        state().front = Some(window);
    }
    works
}

pub fn set_title(window: Handle, title: &str) -> bool {
    with(window, |open| open.window.title = title.to_owned()).is_some()
}

pub fn send_input(press: Press, down: bool) -> bool {
    let mut state = state();
    let front = state.front;
    state.inputs.push((front, press, down));
    true
}

pub fn cursor() -> [i32; 2] {
    [400, 300]
}

pub fn work_area() -> Option<ScreenArea> {
    Some(ScreenArea { left: 0, top: 0, right: 1920, bottom: 1040 })
}

pub fn frame_of(_window: Handle) -> Option<[i32; 2]> {
    Some([16, 39])
}

pub fn resize_window(window: Handle, width: i32, height: i32) -> Option<[i32; 2]> {
    with(window, |open| {
        open.window.width = width.max(open.smallest[0]);
        open.window.height = height.max(open.smallest[1]);
        [open.window.width, open.window.height]
    })
}

pub fn stack_window(window: Handle, _behind: Option<Handle>, x: i32, y: i32) -> bool {
    with(window, |open| open.position = [x, y]).is_some()
}

/// The keyboard is a Turkish one.
pub fn key_of(letter: char) -> Option<u16> {
    match letter {
        'ı' => Some(0x49),
        'i' => Some(0xDE),
        'ş' => Some(0xBA),
        letter => letter.is_ascii_alphanumeric().then(|| letter.to_ascii_uppercase() as u16),
    }
}

pub struct GlobalShortcut(Shortcut);

impl GlobalShortcut {
    pub fn register(shortcut: Shortcut) -> io::Result<Self> {
        let mut state = state();
        if state.shortcuts.contains(&shortcut) {
            return Err(io::Error::from_raw_os_error(1409));
        }
        state.shortcuts.push(shortcut);
        Ok(Self(shortcut))
    }
}

impl Drop for GlobalShortcut {
    fn drop(&mut self) {
        state().shortcuts.retain(|shortcut| *shortcut != self.0);
    }
}

pub fn is_admin() -> bool {
    state().admin
}

/// Counts as a link, so tests can see it.
pub fn restart_as_admin(_owner: isize, arguments: &[String]) -> io::Result<()> {
    state().links.push(arguments.join(" "));
    Ok(())
}

pub struct NamedMutex {
    name: String,
    pub owned: bool,
}

impl NamedMutex {
    pub fn create(name: &str) -> io::Result<Self> {
        state().mutexes.push(name.to_owned());
        Ok(Self { name: name.to_owned(), owned: true })
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        state().mutexes.retain(|name| *name != self.name);
    }
}

pub struct FileLock(PathBuf);

impl FileLock {
    pub fn new(path: &Path) -> io::Result<Self> {
        let mut state = state();
        if state.locks.iter().any(|locked| locked == path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        state.locks.push(path.to_owned());
        Ok(Self(path.to_owned()))
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        state().locks.retain(|locked| *locked != self.0);
    }
}

/// Files are signed by what is written in them.
pub fn signer_of(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// Works like Handle64.
pub struct TrustedProgram;

impl TrustedProgram {
    pub fn copy(source: &Path, organization: &str) -> io::Result<Self> {
        let signed = signer_of(source).as_deref() == Some(organization);
        if signed { Ok(Self) } else { Err(io::Error::other("wrong signature")) }
    }

    pub fn run(&self, arguments: &[&str], _limit: Duration) -> io::Result<(i32, String)> {
        let pid: u32 = arguments[2].parse().unwrap();
        let mut state = state();
        if arguments[3] == "-c" {
            state.handles.retain(|(owner, value, _)| (*owner, value.as_str()) != (pid, arguments[4]));
        }
        let handles = state.handles.iter().filter(|(owner, ..)| *owner == pid);
        let lines: Vec<String> =
            handles.map(|(_, value, description)| format!("{value:>5}: {description}")).collect();
        Ok((0, lines.join("\n")))
    }
}
