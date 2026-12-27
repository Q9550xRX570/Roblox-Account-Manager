//! Building blocks used everywhere: folders, files, settings and results.

pub mod archive;
pub mod atomic;
pub mod file;
pub mod json;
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

/// Prints a line that also ends up in the Console page and the session log.
#[macro_export]
macro_rules! say {
    ($($part:tt)*) => {
        $crate::features::diagnostics::print(format!($($part)*))
    };
}
