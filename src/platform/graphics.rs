//! The memory of the graphics card that programs use.

use std::collections::HashMap;

#[cfg(test)]
pub use super::fake::GraphicsMeter;
#[cfg(not(test))]
pub use super::system::GraphicsMeter;

/// Adds up the values of every program. Their names begin with its number, for example
/// `pid_1234_luid_0x00000000_0x0000C5A4_phys_0`. A program that uses two graphics cards has two of them.
pub fn by_program(values: impl IntoIterator<Item = (String, u64)>) -> HashMap<u32, u64> {
    let mut sums = HashMap::new();
    for (name, bytes) in values {
        let pid = name.strip_prefix("pid_").and_then(|rest| rest.split('_').next()?.parse().ok());
        if let Some(pid) = pid {
            *sums.entry(pid).or_default() += bytes;
        }
    }
    sums
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_cards_are_added_up() {
        let values = [
            ("pid_1234_luid_0x00000000_0x0000C5A4_phys_0", 700),
            ("pid_1234_luid_0x00000000_0x0000D111_phys_0", 50),
            ("pid_99_luid_0x00000000_0x0000C5A4_phys_0", 1),
            ("_total", 5000),
            ("pid_x_luid", 9),
        ];
        let sums = by_program(values.map(|(name, bytes)| (name.to_owned(), bytes)));
        assert_eq!(sums, HashMap::from([(1234, 750), (99, 1)]));
    }
}
