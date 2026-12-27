//! Stand-ins for systems other than Windows.
#![cfg_attr(test, allow(dead_code))]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::files::FileRequest;
use super::process::Running;

pub mod machine;

pub fn system_name() -> String {
    std::env::consts::OS.to_owned()
}

pub fn native_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
}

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
