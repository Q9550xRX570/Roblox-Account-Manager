//! The icon next to the clock.

pub use super::system::Tray;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayError {
    /// There is no place for icons.
    Unavailable,
    NoIcon,
    Failed(String),
}
