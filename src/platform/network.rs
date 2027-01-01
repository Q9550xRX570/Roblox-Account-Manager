//! Reaching other computers.

/// The number Windows has for a ping without a reply in time, `IP_REQ_TIMED_OUT`.
pub const NO_REPLY: u32 = 11010;

#[cfg(test)]
pub use super::fake::ping;
#[cfg(not(test))]
pub use super::system::ping;
