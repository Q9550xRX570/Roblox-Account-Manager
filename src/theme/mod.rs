//! Themes: color roles, presets, saved themes and background media.

pub mod colors;
pub mod library;
pub mod media;
pub mod model;

pub use colors::{Palette, Rgb, Role};
pub use library::{Import, Library};
pub use model::{Background, Theme, ThemeError};
