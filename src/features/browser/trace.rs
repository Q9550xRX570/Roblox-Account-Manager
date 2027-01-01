//! Writes down what happens while somebody signs in. The check of Roblox for people can end on a missing page, and only
//! the computer where that happens can tell why.

use serde_json::Value;

use super::ends_check;
use super::session::Session;
use crate::say;

/// Looks at the check, when the page shows it: whether the page and the script of the check work like in an app, where
/// its last page is meant for the app, and whether the page listens to the result.
pub const CHECK: &str = "(function() {
    if (!document.getElementById('px-captcha')) return null;
    var script = document.getElementById('captcha-v2-block-script');
    var mode = /[?&]m=([01])(?![^&#])/.exec(script && script.src || '');
    return [window._pxMobile === undefined ? 'not set' : window._pxMobile ? 'yes' : 'no',
        mode ? ['no', 'yes'][mode[1]] : 'unknown', typeof window._pxOnCaptchaSuccess === 'function' ? 'yes' : 'no'];
})()";
/// Only read after a change, so the page is not asked for more than it was before.
const WINDOW: &str = "(function() {
    var page = performance.getEntriesByType('navigation')[0];
    return [page && page.redirectCount || 0, outerWidth, outerHeight, innerWidth, innerHeight,
        Math.round(devicePixelRatio * 100) / 100, navigator.webdriver ? 'yes' : 'no'];
})()";

#[derive(Clone, Debug, Default, PartialEq)]
struct Page {
    /// Without anything that could be a secret.
    address: String,
    /// When it was loaded. The same page with another time was loaded again.
    loaded: Value,
    /// What [`CHECK`] has found.
    check: Value,
}

/// The pages of one browser.
pub struct Trace {
    name: String,
    page: Page,
}

impl Trace {
    pub fn new(browser: &str, index: usize, count: usize) -> Self {
        let which = if count > 1 { format!(" {}/{count}", index + 1) } else { String::new() };
        let page = Page { address: "start".into(), ..Page::default() };
        Self { name: format!("Sign-in{which} with {browser}"), page }
    }

    pub fn note(&self, text: &str) {
        say!("[INFO] {}: {text}", self.name);
    }

    /// Takes the address of the page, when it was loaded and what [`CHECK`] says. Writes down what has changed.
    pub fn look(&mut self, session: &mut Session, url: &str, loaded: &Value, check: &Value) {
        let page = Page { address: shown(url), loaded: loaded.clone(), check: check.clone() };
        if page == self.page {
            return;
        }
        let window = session.evaluate(WINDOW).unwrap_or_default();
        for line in describe(&self.page, &page, &window) {
            self.note(&line);
        }
        self.page = page;
    }
}

fn describe(old: &Page, new: &Page, window: &Value) -> Vec<String> {
    let part = |index: usize| window[index].as_str().map_or_else(|| window[index].to_string(), str::to_owned);
    let size = match window {
        // The page has changed again already.
        Value::Null => "window unknown".to_owned(),
        _ => {
            let [width, height, inner_width, inner_height, scale, webdriver] = [1, 2, 3, 4, 5, 6].map(part);
            format!(
                "window {width} x {height}, page {inner_width} x {inner_height}, scale {scale}, webdriver {webdriver}"
            )
        }
    };
    let mut lines = Vec::new();
    let is_other = (&old.address, &old.loaded) != (&new.address, &new.loaded);
    if is_other {
        lines.push(format!("{} -> {}, redirects {}, {size}", old.address, new.address, part(0)));
    }
    if let Some([page, script, listens]) = new.check.as_array().map(Vec::as_slice)
        && (is_other || new.check != old.check)
    {
        let [page, script, listens] = [page, script, listens].map(|value| value.as_str().unwrap_or_default());
        lines.push(format!("check shown, app mode of page {page}, of script {script}, page listens {listens}, {size}"));
    } else if !is_other {
        lines.push("check gone, the page is the same".into());
    }
    lines
}

/// The address without its parameters and without the numbers and keys that can be in it. Only the last page of the
/// check keeps its status.
fn shown(url: &str) -> String {
    let Some(rest) = url.strip_prefix("https://") else {
        return if url == "about:blank" { "empty page" } else { "another website" }.to_owned();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, rest) = rest.split_at(end);
    let is_plain = host.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte));
    if !is_plain || host != "roblox.com" && !host.ends_with(".roblox.com") {
        return "another website".to_owned();
    }
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let is_word =
        |part: &&str| part.len() <= 32 && part.bytes().all(|byte| byte.is_ascii_alphabetic() || b"-_.".contains(&byte));
    let parts: Vec<&str> = path.split('/').map(|part| if is_word(&part) { part } else { "#" }).collect();
    let mut text = format!("{host}{}", parts.join("/"));
    if ends_check(url) {
        let query = rest.split('#').next().unwrap_or_default().split_once('?').map_or("", |(_, query)| query);
        let status = query.split('&').find_map(|pair| pair.strip_prefix("status="));
        let is_short = |status: &&str| {
            status.len() <= 12 && status.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        };
        text +=
            &format!(" (status {})", status.map_or("missing", |status| Some(status).filter(is_short).unwrap_or("#")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn addresses_are_shown_without_secrets() {
        for (url, text) in [
            ("about:blank", "empty page"),
            ("https://www.roblox.com", "www.roblox.com"),
            ("https://www.roblox.com/tr/login?returnUrl=secret#secret", "www.roblox.com/tr/login"),
            ("https://www.roblox.com/users/123456/profile", "www.roblox.com/users/#/profile"),
            ("https://www.roblox.com/share/aB3xY9secret", "www.roblox.com/share/#"),
            (
                "https://www.roblox.com/tr/captcha_close?uuid=secret&status=-1",
                "www.roblox.com/tr/captcha_close (status -1)",
            ),
            ("https://www.roblox.com/captcha_close?status=0&vid=secret#x", "www.roblox.com/captcha_close (status 0)"),
            ("https://www.roblox.com/captcha_close/?uuid=secret", "www.roblox.com/captcha_close/ (status missing)"),
            ("https://www.roblox.com/captcha_close?status=a.long.secret", "www.roblox.com/captcha_close (status #)"),
            ("https://www.roblox.com/login?status=secret", "www.roblox.com/login"),
            ("https://somebody:secret@www.roblox.com/login", "another website"),
            ("https://www.roblox.com.example.com/secret", "another website"),
            ("http://www.roblox.com/secret", "another website"),
            ("data:text/html,secret", "another website"),
        ] {
            assert_eq!(shown(url), text);
        }
    }

    #[test]
    fn every_change_is_described_once() {
        let page =
            |address: &str, loaded: i64, check: Value| Page { address: address.into(), loaded: loaded.into(), check };
        let window = json!([2, 500, 600, 484, 513, 1.25, "yes"]);
        let size = "window 500 x 600, page 484 x 513, scale 1.25, webdriver yes";
        let check = || json!(["not set", "yes", "yes"]);
        let shown = format!("check shown, app mode of page not set, of script yes, page listens yes, {size}");
        let (login, last) = (page("login", 1, Value::Null), page("last (status -1)", 3, Value::Null));
        let describe = |old: &Page, new: &Page| describe(old, new, &window);
        assert_eq!(describe(&login, &page("login", 1, check())), [shown.clone()]);
        assert_eq!(describe(&page("login", 1, check()), &login), ["check gone, the page is the same"]);
        let moved = format!("login -> last (status -1), redirects 2, {size}");
        assert_eq!(describe(&page("login", 1, check()), &last), [moved]);
        let again = format!("login -> login, redirects 2, {size}");
        assert_eq!(describe(&login, &page("login", 2, check())), [again, shown]);
        let unknown = super::describe(&login, &last, &Value::Null);
        assert_eq!(unknown, ["login -> last (status -1), redirects null, window unknown"]);
    }
    /// Uses the browser of the development machine. Without one there is nothing to test.
    #[test]
    fn the_page_tells_what_the_check_does() {
        let program = std::path::PathBuf::from("/opt/pw-browsers/chromium");
        if cfg!(windows) || !program.exists() {
            return;
        }
        let browser = super::super::find::Browser { label: "Chromium", program, is_firefox: false };
        let mut session = Session::start(&browser, &["--headless", "--no-sandbox"]).unwrap();
        let script = |mode: &str| {
            format!("<script id=captcha-v2-block-script type=x src='https://example.com/?a=x{mode}&u=x'></script>")
        };
        let listens = "<script>window._pxOnCaptchaSuccess = function() {}</script>";
        let mut loaded = Vec::new();
        for (page, check) in [
            (format!("<p>{listens}{}", script("&m=1")), Value::Null),
            (format!("<div id=px-captcha></div>{listens}{}", script("&m=1")), json!(["not set", "yes", "yes"])),
            (format!("<div id=px-captcha></div>{}", script("&m=0")), json!(["not set", "no", "no"])),
            (format!("<div id=px-captcha></div>{}", script("&m=12")), json!(["not set", "unknown", "no"])),
            ("<div id=px-captcha></div><script>_pxMobile = true</script>".into(), json!(["yes", "unknown", "no"])),
            ("<div id=px-captcha></div><script>_pxMobile = false</script>".into(), json!(["no", "unknown", "no"])),
        ] {
            session.open(&format!("data:text/html,{page}")).unwrap();
            let look = session.evaluate(&super::super::look_script()).unwrap();
            assert_eq!(look[3], check, "{page}");
            loaded.push(look[2].as_f64().unwrap());
        }
        assert!(loaded.is_sorted() && loaded[0] < loaded[5], "{loaded:?}");
        let window = session.evaluate(WINDOW).unwrap();
        assert_eq!(
            (&window[0], &window[1], &window[2], &window[6]),
            (&json!(0), &json!(500), &json!(600), &json!("yes"))
        );
    }
}
