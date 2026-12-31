//! What the user is told with a notification of Windows.

use std::collections::HashMap;

/// The setting that allows notifications.
pub const SETTING: &str = "windows_notifications";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Roblox refused this cookie of an account.
    SignIn { account: String, cookie: String },
    /// Auto-Rejoin has given up.
    Stopped { account: String, reason: String },
}

impl Notice {
    fn account(&self) -> &str {
        match self {
            Self::SignIn { account, .. } | Self::Stopped { account, .. } => account,
        }
    }

    fn describe(&self) -> [String; 2] {
        match self {
            Self::SignIn { account, .. } => {
                ["Sign In Again".into(), format!("Roblox does not accept the cookie of {account} any more.")]
            }
            Self::Stopped { account, reason } => {
                ["Auto-Rejoin Has Stopped".into(), format!("{account} is not watched any more: {reason}.")]
            }
        }
    }
}

/// Collects notices, so ten accounts at once are one notification.
#[derive(Default)]
pub struct Notices {
    waiting: Vec<Notice>,
    /// The refused cookies the user knows about, by account.
    told: HashMap<String, String>,
}

impl Notices {
    /// Returns whether it is new. A refused cookie is found again with every check.
    pub fn add(&mut self, notice: Notice) -> bool {
        if let Notice::SignIn { account, cookie } = &notice
            && self.told.insert(account.clone(), cookie.clone()).as_ref() == Some(cookie)
        {
            return false;
        }
        self.waiting.push(notice);
        true
    }

    /// Title and text for everything that waits.
    pub fn take(&mut self) -> Option<[String; 2]> {
        let notices = std::mem::take(&mut self.waiting);
        let mut accounts: Vec<&str> = notices.iter().map(Notice::account).collect();
        accounts.sort_unstable();
        accounts.dedup();
        match (notices.as_slice(), accounts.len()) {
            ([], _) => None,
            ([.., last], 1) => Some(last.describe()),
            (_, count) => {
                let mut names = accounts.iter().take(5).copied().collect::<Vec<_>>().join(", ");
                if count > 5 {
                    names += &format!(" and {} more", count - 5);
                }
                Some([format!("{count} Accounts Need You"), format!("Signed out or not watched any more: {names}.")])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign_in(account: &str, cookie: &str) -> Notice {
        Notice::SignIn { account: account.into(), cookie: cookie.into() }
    }

    #[test]
    fn a_refused_cookie_is_told_once() {
        let mut notices = Notices::default();
        assert!(notices.add(sign_in("A", "old")));
        assert!(!notices.add(sign_in("A", "old")));
        assert_eq!(notices.take().unwrap()[0], "Sign In Again");
        assert_eq!(notices.take(), None);
        assert!(!notices.add(sign_in("A", "old")));
        assert!(notices.add(sign_in("A", "new")));
    }

    #[test]
    fn several_accounts_are_one_notification() {
        let mut notices = Notices::default();
        for index in 0..7 {
            notices.add(sign_in(&format!("A{index}"), "x"));
        }
        notices.add(Notice::Stopped { account: "A0".into(), reason: "max retries".into() });
        let [title, text] = notices.take().unwrap();
        assert_eq!(title, "7 Accounts Need You");
        assert!(text.ends_with("A0, A1, A2, A3, A4 and 2 more."), "{text}");
        // Windows shows at most 255 letters.
        assert!(text.chars().count() < 255);
    }
}
