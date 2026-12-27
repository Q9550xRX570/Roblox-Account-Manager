//! Searching and ordering the account list.

use std::collections::{HashMap, HashSet};

use super::Account;

/// Whether every word of the search is in the name, group, note or user ID.
pub fn matches(account: &Account, group: Option<&str>, query: &str) -> bool {
    let text = format!(
        "{} {} {} {}",
        account.username,
        group.unwrap_or(""),
        account.note,
        account.user_id
    )
    .to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

pub fn filter<'a>(
    accounts: &'a [Account],
    query: &str,
    groups: &HashMap<String, String>,
) -> Vec<&'a Account> {
    accounts
        .iter()
        .filter(|account| {
            matches(
                account,
                groups.get(&account.username).map(String::as_str),
                query,
            )
        })
        .collect()
}

/// Moves accounts as one block in front of another one. `None` moves them behind the
/// last visible account.
pub fn move_accounts(
    order: &[String],
    moved: &[String],
    before: Option<&str>,
    visible: &[String],
) -> Vec<String> {
    let moved: HashSet<&str> = moved
        .iter()
        .map(String::as_str)
        .filter(|name| contains(order, name))
        .collect();
    if moved.is_empty() || before.is_some_and(|before| !contains(order, before)) {
        return order.to_vec();
    }
    let mut before = before;
    if let Some(name) = before.filter(|name| moved.contains(name)) {
        // Dropped inside of the block, use the next account behind it.
        let tail = visible.iter().skip_while(|shown| *shown != name);
        before = tail
            .map(String::as_str)
            .find(|shown| !moved.contains(shown));
    }
    let (block, mut rest): (Vec<_>, Vec<_>) = order
        .iter()
        .cloned()
        .partition(|name| moved.contains(name.as_str()));
    let index = match before {
        Some(before) => rest.iter().position(|name| name == before),
        None => visible
            .iter()
            .rfind(|shown| contains(&rest, shown))
            .and_then(|last| rest.iter().position(|name| name == last))
            .map(|index| index + 1),
    }
    .unwrap_or(rest.len());
    rest.splice(index..index, block);
    rest
}

fn contains(names: &[String], name: &str) -> bool {
    names.iter().any(|known| known == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn search_covers_all_visible_details() {
        let account = Account {
            username: "ÇağlaX".into(),
            note: "Main farm".into(),
            user_id: "123".into(),
            ..Account::default()
        };
        for query in ["", "çağ", "FARM main", "123 çağla", "alts"] {
            assert!(matches(&account, Some("Alts"), query), "{query}");
        }
        assert!(!matches(&account, None, "alts") && !matches(&account, None, "main shop"));
    }

    #[test]
    fn accounts_are_moved_as_a_block() {
        let order = names("a b c d e");
        let moved = |what: &str, before: Option<&str>, visible: &str| {
            move_accounts(&order, &names(what), before, &names(visible)).join(" ")
        };
        assert_eq!(moved("e", Some("b"), "a b c d e"), "a e b c d");
        assert_eq!(moved("d a", Some("c"), "a b c d e"), "b a d c e");
        assert_eq!(
            moved("a", None, "a b c"),
            "b c a d e",
            "behind the last visible one"
        );
        assert_eq!(moved("b c", Some("c"), "a b c d e"), "a b c d e");
        assert_eq!(moved("a c", Some("c"), "a b c d e"), "b a c d e");
        assert_eq!(moved("x", Some("a"), "a"), "a b c d e");
        assert_eq!(moved("a", Some("x"), "a"), "a b c d e");
    }
}
