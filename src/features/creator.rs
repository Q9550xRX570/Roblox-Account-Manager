//! Suggests names and passwords for new accounts. People sign up on Roblox's own page,
//! this only saves typing and adds the finished account to the list.

use crate::accounts::encryption::random_bytes;

pub const MOST_ACCOUNTS: usize = 100;
/// Browsers that are open at the same time.
pub const MOST_BROWSERS: usize = 5;
pub const LONGEST_PREFIX: usize = 14;
const LONGEST_NAME: usize = 20;
const SUFFIX: usize = 6;

const ADJECTIVES: [&str; 20] = [
    "Bright", "Calm", "Clever", "Cool", "Cosmic", "Happy", "Jolly", "Kind", "Lucky", "Mellow",
    "Mighty", "Neon", "Quick", "Silent", "Solar", "Swift", "Tiny", "Urban", "Wild", "Wise",
];
const NOUNS: [&str; 20] = [
    "Badger", "Beacon", "Comet", "Falcon", "Forest", "Fox", "Galaxy", "Harbor", "Koala", "Maple",
    "Meteor", "Otter", "Panda", "Pixel", "Raven", "River", "Robin", "Tiger", "Voyager", "Wolf",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreatorOptions {
    pub custom_prefix: bool,
    pub prefix: String,
    /// Used for every account. Empty means a new one each time.
    pub password: String,
}

fn is_prefix(text: &str) -> bool {
    text.len() <= LONGEST_PREFIX
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Picks evenly, with random numbers that can not be predicted.
fn below(limit: usize) -> usize {
    (u64::from_le_bytes(random_bytes()) % limit as u64) as usize
}

fn pick(characters: &[u8], count: usize) -> String {
    (0..count)
        .map(|_| characters[below(characters.len())] as char)
        .collect()
}

const LETTERS_AND_DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

impl CreatorOptions {
    /// Returns the title and text of a message when something can not be used.
    pub fn check(&self) -> Result<(), (&'static str, &'static str)> {
        if self.custom_prefix && !is_prefix(self.prefix.trim()) {
            return Err((
                "Invalid Prefix",
                "The prefix must only contain letters, numbers, and _. It cannot start with _.\n\nRoblox account \
                 creation was not launched.",
            ));
        }
        if !self.password.is_empty() && self.password.chars().count() < 8 {
            return Err((
                "Invalid Password",
                "The custom password must contain at least 8 characters.",
            ));
        }
        Ok(())
    }

    pub fn suggest_name(&self) -> String {
        let mut name = if self.custom_prefix {
            self.prefix.trim().to_owned()
        } else {
            format!(
                "{}{}",
                ADJECTIVES[below(ADJECTIVES.len())],
                NOUNS[below(NOUNS.len())]
            )
        };
        name.truncate(LONGEST_NAME - SUFFIX);
        name + &pick(LETTERS_AND_DIGITS, SUFFIX)
    }

    pub fn suggest_password(&self) -> String {
        if !self.password.is_empty() {
            return self.password.clone();
        }
        const SIGNS: &[u8] = b"!@#$%";
        let all = [LETTERS_AND_DIGITS, SIGNS].concat();
        loop {
            let password = pick(&all, 18);
            let has = |test: fn(&u8) -> bool| password.bytes().any(|byte| test(&byte));
            if has(u8::is_ascii_uppercase)
                && has(u8::is_ascii_lowercase)
                && has(u8::is_ascii_digit)
                && has(|byte| SIGNS.contains(byte))
            {
                return password;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_follow_the_rules() {
        let options = CreatorOptions::default();
        for _ in 0..50 {
            let name = options.suggest_name();
            assert!((8..=LONGEST_NAME).contains(&name.len()), "{name}");
            assert_eq!(options.suggest_password().len(), 18);
        }
        let mine = CreatorOptions {
            custom_prefix: true,
            prefix: "alts_".into(),
            password: "secret-1".into(),
        };
        assert!(mine.suggest_name().starts_with("alts_") && mine.suggest_name().len() == 11);
        assert_eq!(mine.suggest_password(), "secret-1");
    }

    #[test]
    fn wrong_options_are_refused() {
        let title = |prefix: &str, password: &str| {
            let options = CreatorOptions {
                custom_prefix: true,
                prefix: prefix.into(),
                password: password.into(),
            };
            options.check().err().map(|(title, _)| title)
        };
        assert_eq!(title("a_", ""), None);
        for prefix in ["", "_a", "a-b", "abcdefghijklmno", "ä"] {
            assert_eq!(title(prefix, ""), Some("Invalid Prefix"), "{prefix}");
        }
        assert_eq!(title("a", "short"), Some("Invalid Password"));
    }
}
