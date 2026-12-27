//! Windows of other programs, the mouse and the keyboard.

use std::fmt;

#[cfg(test)]
pub use super::fake::{
    conceal_window, cursor, focus_window, foreground_window, frame_of, hide_window,
    maximize_window, place_window, placement_of, resize_window, restore_size, round_corners,
    send_input, set_title, show_window, stack_window, title_of, window_exists, windows_of,
    work_area,
};
#[cfg(not(test))]
pub use super::system::{
    conceal_window, cursor, focus_window, foreground_window, frame_of, hide_window,
    maximize_window, place_window, placement_of, resize_window, restore_size, round_corners,
    send_input, set_title, show_window, stack_window, title_of, window_exists, windows_of,
    work_area,
};

pub use super::system::ColorPick;

/// Identifies a window of any program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(pub isize);

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08X}", self.0)
    }
}

/// A window at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub handle: Handle,
    pub pid: u32,
    pub title: String,
    pub visible: bool,
    /// Belongs to another window of its program.
    pub owned: bool,
    pub width: i32,
    pub height: i32,
}

impl Window {
    fn area(&self) -> i64 {
        i64::from(self.width.max(0)) * i64::from(self.height.max(0))
    }
}

/// The window of a client that shows the game: the biggest one that has a title.
pub fn main_window(windows: &[Window], pid: u32, hidden_too: bool) -> Option<&Window> {
    let of_client = windows.iter().filter(|window| {
        window.pid == pid
            && !window.owned
            && (window.visible || hidden_too)
            && !window.title.trim().is_empty()
            && window.area() > 0
    });
    of_client.max_by_key(|window| (window.area(), window.handle))
}

/// Where a window is and whether it is maximized, to put it back later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowPlacement {
    pub flags: u32,
    pub show: u32,
    pub minimized: [i32; 2],
    pub maximized: [i32; 2],
    pub normal: [i32; 4],
}

/// Part of the screen in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
