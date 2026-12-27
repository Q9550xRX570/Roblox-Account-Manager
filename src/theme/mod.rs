//! Themes: color roles, presets, saved themes and background media.

pub mod colors;
pub mod model;

pub use colors::{Palette, Rgb, Role};
pub use model::{Background, Theme, ThemeError};
