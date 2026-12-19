//! Roblox Account Manager desktop UI crate (`egui`/`eframe` + `glow`).

pub mod app;
pub mod icons;
pub mod logging;
pub mod platform;
pub mod state;
pub mod theme;
pub mod ui_prefs;
pub mod views;
pub mod worker;

pub use app::RamApp;
