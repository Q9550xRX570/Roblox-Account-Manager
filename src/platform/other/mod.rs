//! Stand-ins for systems other than Windows.
#![cfg_attr(test, allow(dead_code))]

use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::ui::glyphs::Smoothing;

use super::files::{self, FileRequest};
use super::keys::{Press, Shortcut};
use super::process::Running;
use super::screen::{Handle, ScreenArea, Window, WindowPlacement};
use super::tray::{TrayError, TrayEvent};

pub mod machine;

pub fn system_name() -> String {
    std::env::consts::OS.to_owned()
}

pub fn native_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
}

/// The program is only for Windows, here the bytes are only made unreadable for people.
pub fn protect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    Ok(bytes.iter().map(|byte| byte ^ 0x5A).collect())
}

pub fn unprotect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    protect(bytes)
}

pub fn hide_console(_command: &mut Command) {}

/// Starts a program without waiting for it.
pub fn start_program(program: &Path, arguments: &[&str]) -> io::Result<()> {
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// Opens a link, a file or a folder with the program that is registered for it.
pub fn open_link(link: &str) -> io::Result<()> {
    start_program(Path::new("xdg-open"), &[link])
}

pub fn active_window() -> isize {
    0
}

pub fn choose_file(_request: &FileRequest, _owner: isize) -> Option<PathBuf> {
    None
}

pub fn ping(_address: std::net::Ipv4Addr, _longest: std::time::Duration) -> Result<std::time::Duration, u32> {
    Err(super::network::NO_REPLY)
}

/// Nobody measures the graphics card here.
pub struct GraphicsMeter;

impl GraphicsMeter {
    pub fn open() -> Option<Self> {
        None
    }

    pub fn read(&mut self) -> Vec<(String, u64)> {
        Vec::new()
    }
}

pub fn processes(_names: &[&str]) -> Vec<Running> {
    Vec::new()
}

pub fn kill_process(_pid: u32) -> Result<(), String> {
    Err("Not available on this system.".into())
}

pub fn command_line(_pid: u32) -> Option<String> {
    None
}

pub fn description(_pid: u32) -> Option<String> {
    None
}

pub fn trim_memory(_pid: u32) -> bool {
    false
}

pub fn file_users(_path: &Path) -> Vec<u32> {
    Vec::new()
}

pub fn windows_of(_pids: &[u32]) -> Vec<Window> {
    Vec::new()
}

pub fn title_of(_window: Handle) -> String {
    String::new()
}

pub fn window_exists(_window: Handle) -> bool {
    false
}

pub fn hide_window(_window: Handle) {}

pub fn show_window(_window: Handle) {}

pub fn conceal_window(_window: Handle) {}

pub fn maximize_window(_window: Handle) {}

pub fn restore_size(_window: Handle) {}

pub fn round_corners(_window: Handle) {}

pub fn placement_of(_window: Handle) -> Option<WindowPlacement> {
    None
}

pub fn place_window(_window: Handle, _placement: &WindowPlacement) {}

pub fn foreground_window() -> Option<Handle> {
    None
}

pub fn focus_window(_window: Handle) -> bool {
    false
}

pub fn set_title(_window: Handle, _title: &str) -> bool {
    false
}

pub fn send_input(_press: Press, _down: bool) -> bool {
    false
}

pub fn cursor() -> [i32; 2] {
    [0, 0]
}

pub fn work_area() -> Option<ScreenArea> {
    None
}

pub fn frame_of(_window: Handle) -> Option<[i32; 2]> {
    None
}

pub fn resize_window(_window: Handle, _width: i32, _height: i32) -> Option<[i32; 2]> {
    None
}

pub fn stack_window(_window: Handle, _behind: Option<Handle>, _x: i32, _y: i32) -> bool {
    false
}

pub fn desktop() -> Option<std::path::PathBuf> {
    None
}

pub fn create_shortcut(path: &Path, shortcut: &files::Shortcut) -> io::Result<()> {
    std::fs::write(path, format!("{} {}", shortcut.target.display(), shortcut.arguments))
}

pub fn key_of(letter: char) -> Option<u16> {
    letter.is_ascii_alphanumeric().then(|| letter.to_ascii_uppercase() as u16)
}

pub struct GlobalShortcut;

impl GlobalShortcut {
    pub fn register(_shortcut: Shortcut) -> io::Result<Self> {
        Ok(Self)
    }
}

pub fn is_shortcut(_message: *const c_void) -> bool {
    false
}

pub fn is_admin() -> bool {
    false
}

pub fn restart_as_admin(_owner: isize, _arguments: &[String]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Other systems do not look for other copies.
pub struct Instance {
    pub is_first: bool,
}

impl Instance {
    pub fn claim(_name: &str) -> io::Result<Self> {
        Ok(Self { is_first: true })
    }

    pub fn call(&self) -> io::Result<()> {
        Ok(())
    }

    pub fn listen(self, _called: impl Fn() + Send + 'static) -> io::Result<()> {
        Ok(())
    }
}

pub struct NamedMutex {
    pub owned: bool,
}

impl NamedMutex {
    pub fn create(_name: &str) -> io::Result<Self> {
        Ok(Self { owned: true })
    }
}

pub struct FileLock;

impl FileLock {
    pub fn new(_path: &Path) -> io::Result<Self> {
        Ok(Self)
    }
}

pub fn signer_of(_path: &Path) -> Option<String> {
    None
}

pub struct TrustedProgram;

impl TrustedProgram {
    pub fn copy(_source: &Path, _organization: &str) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn run(&self, _arguments: &[&str], _limit: Duration) -> io::Result<(i32, String)> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Picking colors from the screen only works on Windows.
pub struct ColorPick;

impl ColorPick {
    pub fn is_possible() -> bool {
        false
    }

    pub fn start() -> Option<Self> {
        None
    }

    pub fn under_mouse(&self) -> Option<([i32; 2], [u8; 3])> {
        None
    }

    pub fn is_done(&self) -> bool {
        false
    }
}

/// The text is gone when this program ends.
pub fn copy_secret(text: String) -> Result<(), String> {
    static CLIPBOARD: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
    let mut clipboard = CLIPBOARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if clipboard.is_none() {
        *clipboard = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
    }
    clipboard.as_mut().map_or(Ok(()), |clipboard| clipboard.set_text(text)).map_err(|error| error.to_string())
}

pub fn set_program_id(_id: &str) {}

pub fn shows_animations() -> bool {
    true
}

/// Other systems keep the window open instead.
pub struct Tray;

impl Tray {
    pub fn new(
        _title: &'static str,
        _file: Option<PathBuf>,
        _presets: impl Fn() -> Vec<String> + Send + 'static,
        _event: impl Fn(TrayEvent) + Send + 'static,
    ) -> Result<Self, TrayError> {
        Err(TrayError::Unavailable)
    }

    pub fn notify(&self, _title: &str, _text: &str) {}
}

/// Videos need the decoders of Windows.
pub struct Videos;

pub enum Video {}

impl Videos {
    pub fn new() -> Result<Self, String> {
        Err("Videos are not supported on this system.".into())
    }

    pub fn open(&self, _path: &Path) -> Result<Video, String> {
        Err("Videos are not supported on this system.".into())
    }
}

impl Video {
    pub fn next(&mut self) -> Result<Option<(image::RgbaImage, Duration)>, String> {
        match *self {}
    }
}

pub fn text_smoothing() -> Smoothing {
    Smoothing::Rgb
}
