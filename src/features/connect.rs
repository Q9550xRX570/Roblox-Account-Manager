//! Makes saved accounts connections (friends) of one of them. Only saved accounts, requests to strangers would be spam.

use std::thread;
use std::time::Duration;

use crate::accounts::AccountStore;
use crate::accounts::store::Account;
use crate::core::{Failure, Outcome};
use crate::roblox::api::{self, Refused};
use crate::say;

/// More at once looks like a program that annoys people.
pub const MOST: usize = 10;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 2500 });

fn user_id(account: &Account) -> Option<u64> {
    account.user_id.parse().ok().or_else(|| api::user_id_of(&account.username))
}

/// Every one of `others` asks `target`, which accepts. Returns what happened, one line for each account.
pub fn connect(store: &AccountStore, target: &str, others: &[String]) -> Outcome<String> {
    let known = |name: &str| {
        let account = store.get(name).filter(|account| !account.cookie.trim().is_empty()).ok_or_else(|| {
            let text = format!("There is no saved cookie for {name}.");
            Failure::new("COOKIE_MISSING", "Account Cookie Missing", text)
        })?;
        let id = user_id(&account).ok_or_else(|| {
            let text = format!("Roblox did not tell the user ID of {name}. Try again in a moment.");
            Failure::new("USER_ID_MISSING", "Account Not Found", text).retryable()
        })?;
        Ok((account, id))
    };
    let (main, main_id) = known(target)?;
    let mut lines = Vec::new();
    for (index, name) in others.iter().filter(|name| *name != target).take(MOST).enumerate() {
        if index > 0 {
            thread::sleep(PAUSE);
        }
        let result = known(name).map_err(|failure| Refused::Other(failure.message)).and_then(|(account, id)| {
            match api::ask_for_connection(main_id, &account.cookie) {
                Ok(()) => api::accept_connection(id, &main.cookie).map(|()| "connected"),
                Err(Refused::Already) => Ok("connected already"),
                Err(problem) => Err(problem),
            }
        });
        let (line, ends) = match result {
            Ok(text) => (text.to_owned(), false),
            Err(Refused::Already) => ("connected already".into(), false),
            Err(Refused::Other(text)) => (text, false),
            Err(Refused::Limited) => ("Roblox wants fewer requests, try again later".into(), true),
            Err(Refused::Check) => ("Roblox wants a check, add this one on the website".into(), true),
        };
        say!("[INFO] Connection {name} -> {target}: {line}");
        lines.push(format!("{name}: {line}"));
        if ends {
            lines.push("The accounts after it were left out.".into());
            break;
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::store::testing::store;
    use crate::net::testing::{reply, reply_with, set};

    #[test]
    fn accounts_ask_and_the_main_one_accepts() {
        let folder = tempfile::tempdir().unwrap();
        // The accounts A, B and C with the user IDs 11, 22 and 33.
        let store = store(folder.path());
        let names = ["A", "B", "C", "gone"].map(str::to_owned);
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = asked.clone();
        set(move |request| {
            if request.url.contains("logout") {
                return reply_with(403, "x-csrf-token", "t");
            }
            seen.borrow_mut().push(request.url.rsplit("users/").next().unwrap().to_owned());
            if request.url.contains("/11/request") && seen.borrow().len() > 2 {
                return reply(400, r#"{"errors":[{"code":5,"message":"The target user is already a friend."}]}"#);
            }
            reply(200, r#"{"success":true}"#)
        });
        let text = connect(&store, "A", &names).unwrap();
        assert_eq!(text, "B: connected\nC: connected already\ngone: There is no saved cookie for gone.");
        assert_eq!(*asked.borrow(), ["11/request-friendship", "22/accept-friend-request", "11/request-friendship"]);
        assert_eq!(connect(&store, "gone", &names).unwrap_err().code, "COOKIE_MISSING");
    }

    #[test]
    fn a_check_or_a_limit_ends_it() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(folder.path());
        let names = ["B", "C"].map(str::to_owned);
        for (status, header, text) in [(429, "retry-after", "fewer requests"), (403, "rblx-challenge-id", "a check")] {
            set(move |request| {
                if request.url.contains("logout") {
                    return reply_with(403, "x-csrf-token", "t");
                }
                reply_with(status, header, "1")
            });
            let answer = connect(&store, "A", &names).unwrap();
            assert!(answer.contains(text) && !answer.contains("C:"), "{answer}");
        }
    }
}
