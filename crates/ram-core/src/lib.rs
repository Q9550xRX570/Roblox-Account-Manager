//! Pure-Rust domain models, redacted secret types, tiling geometry, and core traits.

/// Placeholder crate version marker until Milestone 1 domain types land.
pub const CRATE_NAME: &str = "ram-core";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke() {
        assert_eq!(CRATE_NAME, "ram-core");
    }
}
