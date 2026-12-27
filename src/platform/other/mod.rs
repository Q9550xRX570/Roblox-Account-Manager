//! Stand-ins for systems other than Windows.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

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
