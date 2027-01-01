//! Building blocks used everywhere: folders, files, settings and results.

pub mod archive;
pub mod atomic;
pub mod file;
pub mod format;
pub mod json;
pub mod language;
pub mod paths;
pub mod result;
pub mod settings;
pub mod stop;
pub mod uuid;

pub use result::{Failure, Outcome};
pub use settings::Settings;
pub use stop::{Stop, StopGuard};

/// Shown in the interface and compared with published releases.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The start of the commit GitHub has built this program from. The version stays the same for many of them.
pub fn build() -> &'static str {
    option_env!("GITHUB_SHA").and_then(|commit| commit.get(..7)).unwrap_or("own build")
}

/// Prints a line that also ends up in the Console page and the session log.
#[macro_export]
macro_rules! say {
    ($($part:tt)*) => {
        $crate::features::diagnostics::print(format!($($part)*))
    };
}
