//! The friends of an account and what they are doing.

use std::collections::HashMap;

use crate::accounts::store::Account;
use crate::core::{Failure, Outcome};
use crate::roblox::api::{self, Presence, Unanswered};

/// What a friend does, in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doing {
    /// In a game that can be joined.
    Playing,
    /// In a game, but Roblox does not tell in which server.
    Hidden,
    Online,
    Offline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    pub name: String,
    pub display_name: String,
    pub doing: Doing,
    /// The name of the game, when Roblox tells it.
    pub game: String,
}

impl Friend {
    pub fn describe(&self) -> String {
        match self.doing {
            Doing::Playing if self.game.is_empty() => "In a game".into(),
            Doing::Playing => format!("Playing {}", self.game),
            Doing::Hidden => "In a game, cannot be joined".into(),
            Doing::Online => "Online".into(),
            Doing::Offline => "Offline".into(),
        }
    }

    pub fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        [&self.name, &self.display_name, &self.game].iter().any(|text| text.to_lowercase().contains(&search))
    }
}

fn doing(presence: Option<&Presence>) -> (Doing, String) {
    match presence {
        Some(presence) if presence.in_game => {
            let can_join = presence.place_id.is_some() && presence.game_id.is_some();
            if can_join { (Doing::Playing, presence.last_location.clone()) } else { (Doing::Hidden, String::new()) }
        }
        Some(presence) if presence.online => (Doing::Online, String::new()),
        _ => (Doing::Offline, String::new()),
    }
}

/// Friends who play first, then by name.
pub fn load(account: &Account) -> Outcome<Vec<Friend>> {
    if account.cookie.trim().is_empty() {
        let text = "The selected account does not have a saved Roblox cookie.";
        return Err(Failure::new("COOKIE_MISSING", "Account Cookie Missing", text));
    }
    let name = &account.username;
    let failed = |problem| match problem {
        Unanswered::SignedOut => {
            let text = format!("Roblox rejected the cookie of {name}. Re-add or re-import the account.");
            Failure::new("COOKIE_INVALID", "Account Cookie Invalid", text)
        }
        Unanswered::Limited(_) => {
            let text = "Roblox temporarily rate-limited the request. Wait a moment and try again.";
            Failure::new("RATE_LIMITED", "Roblox Rate Limit", text).retryable()
        }
        Unanswered::NoAnswer => {
            let text = format!("Could not load the friends of {name}.");
            Failure::new("FRIENDS_REQUEST_FAILED", "Friends Could Not Be Loaded", text).retryable()
        }
    };
    let id = account.user_id.parse().ok().or_else(|| api::user_id_of(name));
    let friends = api::friends(id.ok_or_else(|| failed(Unanswered::NoAnswer))?, &account.cookie).map_err(failed)?;
    let ids: Vec<u64> = friends.iter().map(|friend| friend.id).collect();
    let presences: HashMap<u64, Presence> = api::presences(&ids, &account.cookie).map_err(failed)?;
    let mut friends: Vec<Friend> = friends
        .into_iter()
        .map(|user| {
            let (doing, game) = doing(presences.get(&user.id));
            Friend { name: user.name, display_name: user.display_name, doing, game }
        })
        .collect();
    friends.sort_by_cached_key(|friend| (friend.doing, friend.name.to_lowercase()));
    Ok(friends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, reply_with, set};

    fn account() -> Account {
        Account { username: "A".into(), user_id: "1".into(), cookie: "friends test".into(), ..Account::default() }
    }

    #[test]
    fn friends_in_games_are_first() {
        set(|request| {
            if request.url.contains("logout") {
                return reply_with(403, "x-csrf-token", "t");
            }
            if request.url.contains("/v1/users/1/friends") {
                // Roblox leaves the names out.
                return reply(200, r#"{"data":[{"id":2,"name":""},{"id":3},{"id":4},{"id":5},{"id":6}]}"#);
            }
            if request.url.contains("presence") {
                return reply(
                    200,
                    r#"{"userPresences":[
                    {"userId":2,"userPresenceType":0},
                    {"userId":3,"userPresenceType":2,"placeId":null,"lastLocation":""},
                    {"userId":4,"userPresenceType":2,"placeId":9,"gameId":"g","lastLocation":"Some Game"},
                    {"userId":5,"userPresenceType":1}]}"#,
                );
            }
            assert!(request.url.ends_with("/v1/users"), "{}", request.url);
            reply(
                200,
                r#"{"data":[{"id":2,"name":"off","displayName":"Off"},{"id":3,"name":"hidden"},
                {"id":4,"name":"plays"},{"id":5,"name":"online"}]}"#,
            )
        });
        let friends = load(&account()).unwrap();
        let list: Vec<_> = friends.iter().map(|friend| (friend.name.as_str(), friend.describe())).collect();
        // Nobody can join a friend without a name.
        let expected = [
            ("plays", "Playing Some Game"),
            ("hidden", "In a game, cannot be joined"),
            ("online", "Online"),
            ("off", "Offline"),
        ];
        assert_eq!(list, expected.map(|(name, text)| (name, text.to_owned())));
        assert!(friends[0].matches(" some game") && !friends[1].matches("some"));
    }

    #[test]
    fn problems_are_explained() {
        for (status, code) in [(401, "COOKIE_INVALID"), (429, "RATE_LIMITED"), (500, "FRIENDS_REQUEST_FAILED")] {
            set(move |_| reply(status, ""));
            assert_eq!(load(&account()).unwrap_err().code, code);
        }
        assert_eq!(load(&Account::default()).unwrap_err().code, "COOKIE_MISSING");
    }
}
