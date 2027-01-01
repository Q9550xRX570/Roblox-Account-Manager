//! Private server links.

use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::json;

use super::api;
use crate::net::Request;
use crate::say;

/// Where a private server link leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub place_id: String,
    pub link_code: String,
}

fn first<'a>(pattern: &Regex, text: &'a str) -> Option<&'a str> {
    pattern.captures(text)?.get(1).map(|found| found.as_str())
}

/// Reads the place and the code from a link with `privateServerLinkCode`.
pub fn parse_vip(link: &str) -> Option<Target> {
    static VIP: LazyLock<Regex> = LazyLock::new(|| {
        // The name of the game can be missing, and a language like `tr` can come first.
        let address = r"roblox\.com/(?:[A-Za-z]{2}(?:-[A-Za-z]{2})?/)?games/(\d+)(?:/[^?#]*)?";
        Regex::new(&format!(r"{address}\?(?:[^#]*&)?privateServerLinkCode=([A-Za-z0-9_\-]+)")).unwrap()
    });
    let found = VIP.captures(link)?;
    Some(Target { place_id: found[1].to_owned(), link_code: found[2].to_owned() })
}

fn share_code(link: &str) -> Option<&str> {
    static SHARE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"roblox\.com/share[^?#]*\?(?:[^#]*&)?code=([A-Za-z0-9]+)").unwrap());
    first(&SHARE, link)
}

fn read_answer(text: &str) -> Option<Target> {
    static PLACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""placeId"\s*:\s*(\d+)"#).unwrap());
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#""(?:linkCode|privateServerLinkCode|accessCode|linkcode)"\s*:\s*"([A-Za-z0-9_\-]+)""#,
        )
        .unwrap()
    });
    let place_id = first(&PLACE, text)?.to_owned();
    let link_code = first(&CODE, text)?.to_owned();
    say!("[INFO] Resolved share link: placeId={place_id}");
    Some(Target { place_id, link_code })
}

/// Reads VIP links directly and asks Roblox about share links.
pub fn resolve(link: &str, cookie: Option<&str>) -> Option<Target> {
    if let Some(target) = parse_vip(link) {
        return Some(target);
    }
    let code = share_code(link)?;
    say!("[INFO] Resolving share link code: {}...", code.get(..8).unwrap_or(code));
    let cookie = cookie.filter(|cookie| !cookie.is_empty());
    let mut token = cookie.and_then(api::csrf_token);
    for payload in [json!({"linkId": code, "linkType": "Server"}), json!({"code": code, "type": "Server"})] {
        // The second try is with the token Roblox sends along with a refusal.
        for attempt in 0..2 {
            let mut request = Request::post("https://apis.roblox.com/sharelinks/v1/resolve-link")
                .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
                .timeout(10);
            if let Some(cookie) = cookie {
                request = request.cookie(cookie);
            }
            if let Some(token) = &token {
                request = request.header("X-CSRF-TOKEN", token);
            }
            match request.json(&payload).send() {
                Ok(reply) if reply.ok() => {
                    if let Some(target) = read_answer(&reply.text()) {
                        return Some(target);
                    }
                }
                Ok(reply) if attempt == 0 && reply.status == 403 => {
                    if let Some(new) = reply.header("x-csrf-token") {
                        token = Some(new.to_owned());
                        continue;
                    }
                }
                Ok(_) => {}
                Err(error) => say!("[ERROR] resolve-link request failed: {error}"),
            }
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::testing::{reply, reply_with, set};

    #[test]
    fn vip_links_need_no_request() {
        set(|request| panic!("unexpected request to {}", request.url));
        let link = "https://www.roblox.com/games/123/Some-Game?a=b&privateServerLinkCode=99ab";
        let target = Target { place_id: "123".into(), link_code: "99ab".into() };
        assert_eq!(resolve(link, None), Some(target));
        assert_eq!(resolve("https://example.com/", None), None);
        let target = Target { place_id: "5".into(), link_code: "a_b-1".into() };
        for address in ["games/5", "games/5/", "tr/games/5/Oyun", "en-US/games/5/Game"] {
            let link = format!("https://www.roblox.com/{address}?privateServerLinkCode=a_b-1");
            assert_eq!(resolve(&link, None).as_ref(), Some(&target), "{link}");
        }
    }

    #[test]
    fn share_links_are_resolved_with_a_new_token() {
        set(|request| {
            if request.url.ends_with("/v2/logout") {
                return reply(500, "");
            }
            assert!(String::from_utf8_lossy(&request.body).contains("abcdef0123"));
            if request.headers.iter().any(|(name, value)| *name == "X-CSRF-TOKEN" && value == "t") {
                reply(200, r#"{"data": {"placeId": 7, "linkCode": "code_-1"}}"#)
            } else {
                reply_with(403, "x-csrf-token", "t")
            }
        });
        let target = Target { place_id: "7".into(), link_code: "code_-1".into() };
        for query in ["code=abcdef0123&type=Server", "type=Server&code=abcdef0123"] {
            let link = format!("https://www.roblox.com/share?{query}");
            assert_eq!(resolve(&link, Some("c")).as_ref(), Some(&target), "{query}");
        }
        assert_eq!(share_code("https://www.roblox.com/share?barcode=abc"), None);
    }
}
