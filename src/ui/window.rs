//! What a window looks like, independent of the operating system.

use egui::{Pos2, Vec2};

use crate::ui::pages::Page;

/// Identifies a window for as long as it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowKey {
    Main,
    /// A page the user moved to its own window.
    Page(Page),
    Dialog(u64),
    /// The note next to the mouse pointer while Anti-AFK is about to run.
    MouseNote,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Middle of the screen the window opens on.
    ScreenCenter,
    /// Middle of another window.
    Over(WindowKey),
    /// Next to the mouse, wherever it goes.
    Mouse,
    At(Pos2),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowSpec {
    pub key: WindowKey,
    pub title: String,
    pub size: Vec2,
    pub min_size: Option<Vec2>,
    pub resizable: bool,
    /// Title bar and border from the operating system.
    pub framed: bool,
    /// Round corners for a window without a frame. Windows 11 cuts them, older systems leave them square.
    pub rounded: bool,
    pub on_top: bool,
    pub visible: bool,
    /// Whether the window has a button on the taskbar.
    pub taskbar: bool,
    /// The window stays above its owner and closes with it.
    pub owner: Option<WindowKey>,
    /// Blocks every other window until it is closed.
    pub modal: bool,
    /// The mouse goes through the window.
    pub passive: bool,
    pub placement: Placement,
}

impl WindowSpec {
    pub fn dialog(id: u64, title: impl Into<String>, size: Vec2, owner: WindowKey) -> Self {
        Self {
            key: WindowKey::Dialog(id),
            title: title.into(),
            size,
            min_size: None,
            resizable: false,
            framed: true,
            rounded: false,
            on_top: false,
            visible: true,
            taskbar: false,
            owner: Some(owner),
            modal: true,
            passive: false,
            placement: Placement::Over(owner),
        }
    }
}

/// What happened to a window outside of the interface code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowNews {
    /// Close button or Alt+F4.
    CloseRequested,
    Resized(Vec2),
    Moved(Pos2),
    Focused(bool),
    Minimized(bool),
    Maximized(bool),
}

/// Something a window should do once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRequest {
    /// Bring it to the front.
    Focus,
    Minimize,
    /// Fill the screen, or go back to the size before.
    ToggleMaximized,
    /// Put a text on the clipboard.
    Copy(String),
    /// The same for passwords and cookies, Windows does not remember them.
    CopySecret(String),
}
