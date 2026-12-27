//! Random names for things that must not collide.

/// A new random UUID.
pub fn new() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("the system provides random numbers");
    // Version 4, the usual variant.
    bytes[6] = bytes[6] & 0x0F | 0x40;
    bytes[8] = bytes[8] & 0x3F | 0x80;
    let mut text = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// Whether a text is a UUID in its usual form.
pub fn is_valid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_valid_and_different() {
        let (first, second) = (new(), new());
        assert!(is_valid(&first) && is_valid(&second));
        assert_ne!(first, second);
        assert_eq!(&first[14..15], "4");
        for wrong in [
            "",
            "../outside",
            "5A9C6B19-734A-5CFE-8053-18FFB1D8FA18",
            "5a9c6b19734a5cfe805318ffb1d8fa18",
        ] {
            assert!(!is_valid(wrong), "{wrong}");
        }
    }
}
