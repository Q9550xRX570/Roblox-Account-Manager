//! Finding games and their pictures.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;
use std::thread;

use serde_json::Value;

use super::games::Game;
use super::private_servers::encode;
use crate::core::{Failure, Outcome, Stop};
use crate::net::{NetError, Request};
use crate::roblox::is_place_id;

pub const PAGE_SIZE: usize = 40;
const LARGEST_PICTURE: usize = 2 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub games: Vec<Game>,
    /// Asks Roblox for the page after this one. Empty on the last page.
    pub next: String,
}

fn id(value: Option<&Value>) -> String {
    let text = match value {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    };
    if is_place_id(&text) {
        text
    } else {
        String::new()
    }
}

fn failure(message: &str) -> Failure {
    Failure::new("GAME_SEARCH_FAILED", "Games Selector", message).retryable()
}

fn get(url: &str) -> Outcome<Value> {
    let reply = Request::get(url)
        .timeout(10)
        .send()
        .map_err(|error| match error {
            NetError::Other(_) => {
                failure("Roblox returned an unexpected game list. Try searching again.")
            }
            _ => failure("Could not connect to Roblox. Check your connection and try again."),
        })?;
    match reply.status {
        200 => {}
        429 => {
            return Err(failure(
                "Roblox is limiting game searches. Wait a moment and try again.",
            ));
        }
        _ => {
            return Err(failure(
                "Could not load games from Roblox. Try searching again.",
            ));
        }
    }
    let answer = reply.json().ok().filter(Value::is_object);
    answer.ok_or_else(|| failure("Roblox returned an unexpected game list. Try searching again."))
}

/// The popular games, or what fits to a text. Can return several pages at once.
pub fn search(query: &str, session: &str, next: &str) -> Outcome<Vec<Page>> {
    let query: String = query.trim().chars().take(100).collect();
    let wrong = || failure("Roblox returned an unexpected game list. Try searching again.");
    let (records, next) = if query.is_empty() {
        let url = format!("https://apis.roblox.com/explore-api/v1/get-sorts?sessionId={session}");
        let answer = get(&url)?;
        let sorts = answer
            .get("sorts")
            .and_then(Value::as_array)
            .ok_or_else(wrong)?;
        let is = |sort: &&Value, key: &str, value: &str| {
            sort.get(key).and_then(Value::as_str) == Some(value)
        };
        let mut sorts = sorts
            .iter()
            .filter(|sort| is(sort, "contentType", "Games"))
            .peekable();
        let first = sorts.peek().copied();
        let popular = sorts
            .find(|sort| is(sort, "sortId", "top-playing-now"))
            .or(first);
        let games = popular
            .and_then(|sort| sort.get("games")?.as_array())
            .cloned();
        (games.unwrap_or_default(), String::new())
    } else {
        let mut url = format!(
            "https://apis.roblox.com/search-api/omni-search?searchQuery={}&sessionId={session}&pageType=all",
            encode(&query)
        );
        if !next.is_empty() {
            url += &format!("&pageToken={}", encode(next));
        }
        let answer = get(&url)?;
        let groups = answer
            .get("searchResults")
            .and_then(Value::as_array)
            .ok_or_else(wrong)?;
        let records = groups
            .iter()
            .filter(|group| group.get("contentGroupType").and_then(Value::as_str) == Some("Game"))
            .filter_map(|group| group.get("contents")?.as_array())
            .flatten()
            .cloned();
        let next = answer
            .get("nextPageToken")
            .and_then(Value::as_str)
            .unwrap_or_default();
        (records.collect(), next.to_owned())
    };
    let mut known = HashSet::new();
    let mut games: Vec<Game> = records.iter().filter_map(read_game).collect();
    games.retain(|game| known.insert(game.universe_id.clone()));
    if !query.is_empty() {
        games.truncate(PAGE_SIZE);
    }
    let mut pages: Vec<Page> = games
        .chunks(PAGE_SIZE)
        .map(|games| Page {
            games: games.to_vec(),
            next: String::new(),
        })
        .collect();
    if pages.is_empty() {
        pages.push(Page::default());
    }
    if let Some(last) = pages.last_mut() {
        last.next = next;
    }
    Ok(pages)
}

fn read_game(record: &Value) -> Option<Game> {
    let game = Game {
        universe_id: id(record.get("universeId")),
        place_id: id(record.get("rootPlaceId")),
        name: record.get("name")?.as_str()?.trim().to_owned(),
        private_server: String::new(),
    };
    (!game.universe_id.is_empty() && !game.place_id.is_empty() && !game.name.is_empty())
        .then_some(game)
}

/// Addresses of the pictures, by universe ID.
fn picture_urls(universes: &[String]) -> HashMap<String, String> {
    let mut urls = HashMap::new();
    for batch in universes.chunks(PAGE_SIZE) {
        let url = format!(
            "https://thumbnails.roblox.com/v1/games/icons?universeIds={}&size=150x150&format=Png&isCircular=false",
            batch.join(",")
        );
        let Ok(answer) = get(&url) else { continue };
        for entry in answer
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let done = entry.get("state").and_then(Value::as_str) == Some("Completed");
            let image = entry.get("imageUrl").and_then(Value::as_str);
            if let (true, Some(image)) = (done, image) {
                urls.insert(id(entry.get("targetId")), image.to_owned());
            }
        }
    }
    urls
}

/// Pictures are only loaded from Roblox's own servers.
fn is_picture_url(url: &str) -> bool {
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next());
    host.is_some_and(|host| host == "rbxcdn.com" || host.ends_with(".rbxcdn.com"))
}

/// Downloads the pictures of games, a few at a time.
pub fn load_pictures(games: &[Game], stop: &Stop, found: &(dyn Fn(String, Vec<u8>) + Sync)) {
    let universes: BTreeSet<&String> = games
        .iter()
        .map(|game| &game.universe_id)
        .filter(|id| !id.is_empty())
        .collect();
    if universes.is_empty() || stop.is_stopped() {
        return;
    }
    let urls = picture_urls(&universes.into_iter().cloned().collect::<Vec<_>>());
    let queue = Mutex::new(urls.into_iter().filter(|(_, url)| is_picture_url(url)));
    let next = || {
        queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .next()
    };
    let work = || {
        while let Some((universe, url)) = next() {
            if stop.is_stopped() {
                return;
            }
            if let Ok(reply) = Request::get(&url).timeout(10).send()
                && reply.ok()
                && (1..=LARGEST_PICTURE).contains(&reply.body.len())
            {
                found(universe, reply.body);
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(work);
        }
    });
}

/// Looks up what is not known about saved games.
pub fn complete(favorites: &[Game]) -> Vec<Game> {
    let mut universes: HashMap<String, String> = HashMap::new();
    for game in favorites {
        let known = universes
            .get(&game.place_id)
            .is_some_and(|universe| !universe.is_empty());
        if !known {
            let universe = if game.universe_id.is_empty() {
                let url = format!(
                    "https://apis.roblox.com/universes/v1/places/{}/universe",
                    game.place_id
                );
                get(&url)
                    .map(|answer| id(answer.get("universeId")))
                    .unwrap_or_default()
            } else {
                game.universe_id.clone()
            };
            universes.insert(game.place_id.clone(), universe);
        }
    }
    let wanted: BTreeSet<&String> = universes
        .values()
        .filter(|universe| !universe.is_empty())
        .collect();
    let wanted: Vec<String> = wanted.into_iter().cloned().collect();
    let mut names = HashMap::new();
    for batch in wanted.chunks(50) {
        let url = format!(
            "https://games.roblox.com/v1/games?universeIds={}",
            batch.join(",")
        );
        let Ok(answer) = get(&url) else { continue };
        for entry in answer
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if !name.is_empty() {
                names.insert(id(entry.get("id")), name.to_owned());
            }
        }
    }
    let fill = |game: &Game| {
        let universe_id = universes.get(&game.place_id).cloned().unwrap_or_default();
        let name = names
            .get(&universe_id)
            .cloned()
            .unwrap_or_else(|| game.name.clone());
        Game {
            universe_id,
            name,
            ..game.clone()
        }
    };
    favorites.iter().map(fill).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, set};

    #[test]
    fn popular_games_are_split_into_pages() {
        let games: Vec<String> = (1..=45)
            .map(|index| {
                format!(r#"{{"universeId":{index},"rootPlaceId":{index},"name":" G{index} "}}"#)
            })
            .collect();
        let sorts = format!(
            r#"{{"sorts":[{{"contentType":"Games","sortId":"other","games":[]}},
                {{"contentType":"Games","sortId":"top-playing-now","games":[{},{{"name":"broken"}}]}}]}}"#,
            games.join(",")
        );
        set(move |_| reply(200, &sorts));
        let pages = search(" ", "s", "").unwrap();
        assert_eq!(
            pages
                .iter()
                .map(|page| page.games.len())
                .collect::<Vec<_>>(),
            [40, 5]
        );
        assert_eq!(pages[0].games[0].name, "G1");
    }

    #[test]
    fn a_search_continues_with_its_token() {
        set(|request| {
            assert!(
                request.url.contains("searchQuery=a%20b&")
                    && request.url.ends_with("&pageToken=t%3D")
            );
            reply(
                200,
                r#"{"searchResults":[{"contentGroupType":"Game","contents":[
                    {"universeId":1,"rootPlaceId":2,"name":"A"},{"universeId":1,"rootPlaceId":2,"name":"A"}]},
                    {"contentGroupType":"User","contents":[{"universeId":3,"rootPlaceId":4,"name":"B"}]}],
                    "nextPageToken":"next"}"#,
            )
        });
        let pages = search("a b", "s", "t=").unwrap();
        assert_eq!(
            (pages.len(), pages[0].games.len(), pages[0].next.as_str()),
            (1, 1, "next")
        );
    }

    #[test]
    fn problems_are_explained() {
        let message = |status, body: &'static str| {
            set(move |_| reply(status, body));
            search("", "s", "").unwrap_err().message
        };
        assert!(message(429, "").contains("limiting"));
        assert!(message(500, "").contains("Could not load"));
        assert!(message(200, "[]").contains("unexpected"));
    }

    #[test]
    fn pictures_come_from_roblox_only() {
        assert!(is_picture_url("https://tr.rbxcdn.com/a/b"));
        assert!(!is_picture_url("http://tr.rbxcdn.com/a"));
        assert!(!is_picture_url("https://rbxcdn.com.example.org/a"));
    }
}
