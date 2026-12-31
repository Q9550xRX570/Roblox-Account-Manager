//! The icon next to the clock.

pub use super::system::Tray;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    /// Start the preset with this name.
    Preset(String),
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayError {
    /// There is no place for icons.
    Unavailable,
    NoIcon,
    Failed(String),
}
