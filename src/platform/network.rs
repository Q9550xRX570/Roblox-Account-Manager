//! Reaching other computers.

#[cfg(test)]
pub use super::fake::ping;
#[cfg(not(test))]
pub use super::system::ping;
