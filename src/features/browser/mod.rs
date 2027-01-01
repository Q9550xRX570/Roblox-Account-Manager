//! Browsers that are used to sign in.

mod find;
mod session;
mod trace;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::cookies::new_record;
use crate::accounts::store::AccountStore;
use crate::core::{Failure, Outcome, Settings, Stop};
use crate::roblox::api;
use crate::say;
use find::Browser;
use session::{Problem, Session};
use trace::Trace;

const COOKIE: &str = crate::net::ROBLOX_COOKIE;
const LOGIN: &str = "https://www.roblox.com/login";
/// Whether the page is an error of an overloaded server, for example only the words "priority shed".
/// Pages with something to click are left alone, the user may have to confirm something there.
const IS_BUSY: &str = "(function() {
    var page = performance.getEntriesByType('navigation')[0];
    var status = page && page.responseStatus || 0;
    var text = document.body ? document.body.innerText.trim() : '';
    var controls = document.querySelector('form, input, button, a, iframe');
    return !controls && (status === 429 || status >= 500 || text === 'priority shed');
})()";
/// Seconds before each new try, longer every time.
const BUSY_PAUSES: [u64; 5] = [2, 4, 8, 15, 30];
/// Browsers that are open at the same time.
const MOST_BROWSERS: usize = 5;
/// How long somebody can take to sign in.
const LOGIN_TIME: Duration = Duration::from_secs(300);

pub struct Browsers {
    store: Arc<AccountStore>,
    settings: Settings,
    data_dir: PathBuf,
    stop: Stop,
    /// Browsers that are open.
    open: AtomicUsize,
}

/// Counts an open browser.
struct Open<'a>(&'a AtomicUsize);

impl<'a> Open<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count)
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// One browser window in which somebody signs in.
struct SignIn {
    script: String,
    /// The name and the password for the login page.
    login: Option<(String, String)>,
    /// Saved unless another one is typed.
    password: String,
    /// Which of several windows it is.
    index: usize,
    count: usize,
}

/// Whether a page is only shown to people who are signed in.
fn is_signed_in(url: &str) -> bool {
    const PAGES: [&str; 11] = [
        "/home",
        "/games",
        "/catalog",
        "/avatar",
        "/discover",
        "/friends",
        "/profile",
        "/groups",
        "/develop",
        "/create",
        "/transactions",
    ];
    let url = url.to_lowercase();
    let Some((host, path)) = url.strip_prefix("https://").map(|rest| rest.split_once('/').unwrap_or((rest, ""))) else {
        return false;
    };
    let path = format!("/{}", path.split(['?', '#']).next().unwrap_or_default());
    (host == "roblox.com" || host.ends_with(".roblox.com"))
        && !["/login", "/createaccount", "/signup"].iter().any(|page| path.contains(page))
        && PAGES.iter().any(|page| path.contains(page))
}

/// Whether a page is the last one of the check for people. Roblox shows an error there in some languages.
fn ends_check(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://www.roblox.com/") else { return false };
    rest.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').rsplit('/').next() == Some("captcha_close")
}

/// The parts of the login page. Roblox shows people different ones, and the newer one does not have the known names.
/// There the field in front of the password is the one for the user, and the first button with words behind it is the
/// one that signs in.
const FORM: &str = "
    function seen(element) { return element.getClientRects().length > 0; }
    function behind(one, other) { return one.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING; }
    var inputs = Array.from(document.querySelectorAll('input')).filter(seen);
    var pass = document.getElementById('login-password')
        || inputs.find(function(input) { return input.type === 'password'; })
        || inputs.find(function(input) { return /current-password/.test(input.autocomplete); });
    var user = document.getElementById('login-username') || pass && inputs.filter(function(input) {
        return input !== pass && /^(text|email|tel)$/.test(input.type)
            && behind(input, pass) && !input.closest('header, nav, [role=search]');
    }).pop();
    var button = document.getElementById('login-button')
        || pass && Array.from(document.querySelectorAll('button, [role=button]')).find(function(one) {
            return seen(one) && behind(pass, one) && one.textContent.trim() !== '';
        });
    var works = button && !button.disabled && button.getAttribute('aria-disabled') !== 'true';
";
/// What a login page looks like that could not be filled in, without anything that was typed.
const DESCRIBE: &str = "[location.pathname].concat(Array.from(document.querySelectorAll('input')).slice(0, 12)
    .map(function(input) {
        return [input.type, input.id, input.name, input.autocomplete, input.value ? 'written' : 'empty'].join('/');
    })).join(' ')";

/// The address of the page, the password that is typed, when the page was loaded, and the check for people.
fn look_script() -> String {
    format!(
        "(function() {{
        var field = ['login-password', 'signup-password', 'signup-v2-password', 'password']
            .map(function(id) {{ return document.getElementById(id); }})
            .find(function(field) {{ return field; }}) || document.querySelector('input[type=\"password\"]');
        return [location.href, field ? field.value : '', performance.timeOrigin, {}];
    }})()",
        trace::CHECK
    )
}

/// Writes into empty fields of the login page. Answers `ready` when both are written and the button works, `filled`
/// when it is not that far, and `absent` or `other` when there is nothing to do.
fn fill_script(username: &str, password: &str) -> String {
    let [username, password] = [username, password].map(|text| Value::from(text).to_string());
    format!(
        "(function() {{
        if (location.pathname.toLowerCase().indexOf('login') < 0) return 'absent';
        {FORM}
        if (!user || !pass) return 'absent';
        var name = {username}, word = {password};
        if (user.value === name && pass.value === word) return works ? 'ready' : 'filled';
        var isOwn = (user.value === '' || user.value === name) && (pass.value === '' || pass.value === word);
        // Later the user has emptied them, to write something else.
        window.ramSince = window.ramSince || Date.now();
        if (!isOwn || Date.now() - window.ramSince > 15000) return 'other';
        function fill(element, value) {{
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(element, value);
            element.dispatchEvent(new Event('input', {{bubbles: true}}));
            element.dispatchEvent(new Event('change', {{bubbles: true}}));
        }}
        fill(user, name);
        fill(pass, word);
        return 'filled';
    }})()"
    )
}

/// Fills in the login page. The page can load again or empty its fields while it starts, so this looks again and again.
struct Filling {
    script: String,
    /// How often in a row the page was ready.
    ready: u32,
    /// The button is only pressed once. After that something is wrong or Roblox has a question, both are for the user.
    submitted: bool,
    since: Instant,
    warned: bool,
}

impl Filling {
    /// A page that was ready for so many looks does not empty its fields any more.
    const STEADY: u32 = 4;

    fn new(username: &str, password: &str) -> Self {
        let script = fill_script(username, password);
        Self { script, ready: 0, submitted: false, since: Instant::now(), warned: false }
    }

    fn look(&mut self, session: &mut Session) -> Result<(), Problem> {
        let state = match session.evaluate(&self.script) {
            Ok(state) => state,
            // The page changes right now.
            Err(Problem::Failed(_)) => Value::Null,
            Err(Problem::Closed) => return Err(Problem::Closed),
        };
        self.ready = if state == "ready" { self.ready + 1 } else { 0 };
        if self.ready >= Self::STEADY && !self.submitted {
            self.submitted = true;
            if let Err(Problem::Closed) = session.run(&format!("{FORM} if (button) button.click();")) {
                return Err(Problem::Closed);
            }
        }
        if !self.submitted && !self.warned && self.since.elapsed() >= Duration::from_secs(20) {
            self.warned = true;
            let page = session.evaluate(DESCRIBE).unwrap_or_default();
            say!("[WARNING] The login page could not be filled in, please sign in by hand. State {state}, page {page}");
        }
        Ok(())
    }
}

/// Whether the password that was filled in is not the one of the account that has signed in. Who signs in with an email
/// address or a phone number has another name there.
fn belongs_to_another(name: &str, given: &str, user: &str, password: &str) -> bool {
    let is_name = !name.contains('@') && !name.trim_start_matches('+').bytes().all(|byte| byte.is_ascii_digit());
    is_name && password == given && !name.trim().eq_ignore_ascii_case(user)
}

/// Deletes what browsers of an earlier start left behind, for example after a crash.
pub fn clean_up() {
    let work = || {
        let deleted = session::delete_leftovers(&std::env::temp_dir(), Duration::from_secs(60));
        if deleted > 0 {
            say!("[INFO] Deleted {deleted} folder(s) of browsers that were not closed properly.");
        }
    };
    let _ = thread::Builder::new().name("browser-clean-up".into()).spawn(work);
}

impl Browsers {
    pub fn new(data_dir: &Path, store: Arc<AccountStore>, settings: Settings) -> Self {
        Self { store, settings, data_dir: data_dir.to_owned(), stop: Stop::new(), open: AtomicUsize::new(0) }
    }

    /// Closes every browser this program has opened.
    pub fn stop(&self) {
        self.stop.stop();
        let deadline = Instant::now() + Duration::from_secs(8);
        while self.open.load(Ordering::Acquire) > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn find(&self) -> Outcome<Browser> {
        find::find(&self.settings, &self.data_dir)
    }

    fn start(browser: &Browser) -> Outcome<Session> {
        Session::start(browser, &[]).map_err(|error| {
            let label = browser.label;
            say!("[ERROR] {label} could not start: {error}");
            let text = format!("The selected {label} browser could not be opened.");
            Failure::new("BROWSER_START_FAILED", &format!("{label} Could Not Start"), text).detail(error)
        })
    }

    /// Opens the website as one of the accounts. Returns when the page is there.
    pub fn open_home(self: &Arc<Self>, username: &str) -> Outcome {
        let Some(account) = self.store.get(username) else {
            let text = "The selected account is no longer available.";
            return Err(Failure::new("ACCOUNT_NOT_FOUND", "Account Not Found", text));
        };
        if account.cookie.trim().is_empty() {
            let text = "The selected account does not have a saved Roblox cookie.";
            return Err(Failure::new("COOKIE_MISSING", "Account Cookie Missing", text));
        }
        let browser = self.find()?;
        let browsers = self.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        let work = move || {
            let _open = Open::new(&browsers.open);
            let opened = Self::start(&browser).and_then(|mut session| {
                show_home(&mut session, &account.cookie)?;
                Ok(session)
            });
            let mut session = match opened {
                Ok(session) => session,
                Err(failure) => return drop(sender.send(Err(failure))),
            };
            let _ = sender.send(Ok(()));
            // The profile is deleted when the user is done.
            while !browsers.stop.wait(Duration::from_millis(500)) && session.is_open() {}
        };
        let failed = |detail: String| {
            let text = "The selected browser could not open Roblox Home.";
            Failure::new("BROWSER_HOME_FAILED", "Roblox Home Could Not Be Opened", text).detail(detail)
        };
        thread::Builder::new().name("browser-home".into()).spawn(work).map_err(|error| failed(error.to_string()))?;
        receiver.recv().unwrap_or_else(|error| Err(failed(error.to_string())))?;
        say!("[SUCCESS] Opened Browser Home for {username}");
        Ok(())
    }

    /// Waits until somebody has signed in. Returns the name of the account.
    fn sign_in(&self, browser: &Browser, order: SignIn) -> Outcome<String> {
        let _open = Open::new(&self.open);
        let mut session = Self::start(browser)?;
        let _ = session.place(order.index, order.count);
        say!("[INFO] Opening {LOGIN} (instance {}/{})...", order.index + 1, order.count);
        let mut tries = 0;
        while let Err(problem) = session.open(LOGIN) {
            tries += 1;
            let Problem::Failed(detail) = problem else { return Err(closed()) };
            if tries == 3 {
                let text = "The browser opened but the Roblox login page could not be loaded.";
                let failure = Failure::new("BROWSER_NAVIGATION_FAILED", "Roblox Login Could Not Open", text);
                return Err(failure.detail(detail).retryable());
            }
            say!("[WARNING] Navigation attempt {tries} failed, retrying...");
            if self.stop.wait(Duration::from_secs(2)) {
                return Err(closed());
            }
        }
        self.wait_until_ready(&mut session, &BUSY_PAUSES)?;
        if !order.script.trim().is_empty()
            && let Err(problem) = session.run(&order.script)
        {
            say!("[WARNING] Javascript execution failed: {problem:?}");
        }

        let given = order.login.clone();
        let mut password = order.password;
        let filling = order.login.map(|(username, password)| Filling::new(&username, &password));
        let trace = Trace::new(browser.label, order.index, order.count);
        let cookie = self.wait_for_cookie(&mut session, &mut password, filling, trace)?;
        let mut user = None;
        // Nobody wants to sign in again because Roblox was busy for a moment.
        for pause in [1, 2, 4, 8, 0] {
            user = api::authenticated_user(&cookie);
            if user.is_some() || self.stop.wait(Duration::from_secs(pause)) {
                break;
            }
        }
        let user = user.ok_or_else(|| {
            let text = "The login completed, but the account information could not be read.";
            Failure::new("ACCOUNT_EXTRACTION_FAILED", "Account Information Missing", text)
        })?;
        if given.is_some_and(|(name, given)| belongs_to_another(&name, &given, &user.name, &password)) {
            say!("[WARNING] Somebody else has signed in than the entry says, its password is not saved.");
            password.clear();
        }
        self.store
            .insert(&user.name, new_record(&user.name, &cookie, user.id, &password), true)
            .map_err(|error| Failure::unexpected("Saving the account", error))?;
        say!("[SUCCESS] Successfully added account: {}", user.name);
        Ok(user.name)
    }

    /// Loads the page again while Roblox has too much to do and shows an error instead of it.
    fn wait_until_ready(&self, session: &mut Session, pauses: &[u64]) -> Outcome {
        for pause in pauses {
            match session.evaluate(IS_BUSY) {
                Ok(Value::Bool(true)) => {}
                Err(Problem::Closed) => return Err(closed()),
                _ => return Ok(()),
            }
            say!("[WARNING] Roblox is busy and did not show the login page, trying again in {pause} s...");
            if self.stop.wait(Duration::from_secs(*pause)) {
                return Err(closed());
            }
            // The user can have loaded it in the meantime.
            if let Ok(Value::Bool(true)) = session.evaluate(IS_BUSY)
                && let Ok(url) = session.url()
                && let Err(Problem::Closed) = session.open(&url)
            {
                return Err(closed());
            }
        }
        if let Ok(Value::Bool(true)) = session.evaluate(IS_BUSY) {
            let text =
                "Roblox has too much to do right now and does not show its login page. Try again in a few minutes.";
            return Err(Failure::new("ROBLOX_BUSY", "Roblox Is Busy", text).retryable());
        }
        Ok(())
    }

    /// Also keeps the password that is typed, so it can be saved with the account.
    fn wait_for_cookie(
        &self,
        session: &mut Session,
        password: &mut String,
        mut filling: Option<Filling>,
        mut trace: Trace,
    ) -> Outcome<String> {
        let look = look_script();
        let deadline = Instant::now() + LOGIN_TIME;
        let mut stranded: Option<Instant> = None;
        let (mut looked, mut refused, mut refusals) = (Instant::now(), None, 0);
        while Instant::now() < deadline {
            match session.evaluate(&look) {
                Ok(page) => {
                    trace.look(session, page[0].as_str().unwrap_or_default(), &page[2], &page[3]);
                    if let Some(typed) = page[1].as_str().filter(|typed| !typed.is_empty()) {
                        *password = typed.to_owned();
                    }
                    if is_signed_in(page[0].as_str().unwrap_or_default())
                        && let Ok(Some(cookie)) = session.cookie(COOKIE)
                    {
                        return Ok(cookie);
                    }
                    // Roblox can go on to any page after the login, so the cookie counts. It is tried on other pages.
                    if looked.elapsed() >= Duration::from_secs(1) {
                        looked = Instant::now();
                        if let Ok(Some(cookie)) = session.cookie(COOKIE)
                            && refused.as_ref() != Some(&cookie)
                        {
                            if api::authenticated_user(&cookie).is_some() {
                                return Ok(cookie);
                            }
                            // Once more later, Roblox can need a moment.
                            refused = (refusals >= 5).then_some(cookie);
                            refusals = if refused.is_some() { 0 } else { refusals + 1 };
                        }
                    }
                    if !ends_check(page[0].as_str().unwrap_or_default()) {
                        stranded = None;
                    } else if stranded.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(3) {
                        stranded = None;
                        // The check can have worked although its last page is missing.
                        if let Ok(Some(cookie)) = session.cookie(COOKIE) {
                            trace.note("the last page of the check is missing, but the browser is signed in");
                            return Ok(cookie);
                        }
                        say!("[WARNING] The check of Roblox ended on a missing page, the login page is opened again.");
                        if let Err(Problem::Closed) = session.open(LOGIN) {
                            return Err(closed());
                        }
                    }
                }
                Err(Problem::Closed) => return Err(closed()),
                // The page changes right now.
                Err(Problem::Failed(_)) => {}
            }
            if let Some(filling) = &mut filling {
                let was_submitted = filling.submitted;
                if let Err(Problem::Closed) = filling.look(session) {
                    return Err(closed());
                }
                if filling.submitted && !was_submitted {
                    trace.note("the program has filled in the login page and pressed its button");
                }
            }
            if self.stop.wait(Duration::from_millis(150)) {
                return Err(closed());
            }
        }
        let text = "The Roblox browser login did not finish within five minutes.";
        Err(Failure::new("BROWSER_LOGIN_TIMEOUT", "Browser Login Timed Out", text).retryable())
    }

    pub fn add_account(&self, javascript: &str) -> Outcome<String> {
        let order = SignIn { script: javascript.to_owned(), login: None, password: String::new(), index: 0, count: 1 };
        self.sign_in(&self.find()?, order)
    }

    /// Signs in with names and passwords, some at the same time.
    pub fn import(&self, pairs: &[(String, String)]) -> Outcome<String> {
        if pairs.is_empty() {
            let text = "No username:password pairs provided.";
            return Err(Failure::new("ACCOUNT_ADD_FAILED", "Account Could Not Be Added", text));
        }
        let browser = self.find()?;
        let slots = self.settings.integer("import_browser_count", MOST_BROWSERS as i64, 1..=MOST_BROWSERS as i64);
        let order = |index: usize, slot, count| {
            let (username, password) = &pairs[index];
            let login = Some((username.clone(), password.clone()));
            SignIn { script: String::new(), login, password: password.clone(), index: slot, count }
        };
        let (names, failure) = self.sign_in_all(&browser, pairs.len(), slots as usize, order);
        if names.is_empty() {
            return Err(failure.unwrap_or_else(|| {
                let text = format!("Failed to import {} account(s).", pairs.len());
                Failure::new("USER_PASS_IMPORT_FAILED", "User:Pass Import Failed", text)
            }));
        }
        let list: Vec<&str> = names.iter().map(String::as_str).collect();
        Ok(format!("Imported {}/{} account(s). {}", names.len(), pairs.len(), list.join(", ")))
    }

    /// Works through `amount` orders with up to `slots` browsers. Returns the names and the first problem.
    fn sign_in_all(
        &self,
        browser: &Browser,
        amount: usize,
        slots: usize,
        order: impl Fn(usize, usize, usize) -> SignIn + Sync,
    ) -> (BTreeSet<String>, Option<Failure>) {
        let slots = slots.min(amount);
        let next = AtomicUsize::new(0);
        let results = Mutex::new((BTreeSet::new(), None));
        thread::scope(|scope| {
            for slot in 0..slots {
                let (next, results, order) = (&next, &results, &order);
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= amount || self.stop.is_stopped() {
                            break;
                        }
                        let result = self.sign_in(browser, order(index, slot, slots));
                        let mut results = results.lock().unwrap_or_else(PoisonError::into_inner);
                        match result {
                            Ok(name) => _ = results.0.insert(name),
                            Err(failure) => _ = results.1.get_or_insert(failure),
                        }
                    }
                });
            }
        });
        results.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

fn closed() -> Failure {
    let text = "The browser was closed before the login was complete.";
    Failure::new("BROWSER_LOGIN_FAILED", "Browser Login Failed", text)
}

/// Roblox can put a language like `tr` or `pt-br` in front of the page.
fn is_home(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://www.roblox.com/") else { return false };
    let path = path.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    let is_language = |text: &str| {
        matches!(text.len(), 2 | 5) && text.bytes().all(|letter| letter.is_ascii_alphabetic() || letter == b'-')
    };
    path.strip_suffix("home").is_some_and(|before| {
        before.is_empty() || before.strip_suffix('/').is_some_and(is_language)
    })
}

fn show_home(session: &mut Session, cookie: &str) -> Outcome {
    let failed = |problem: Problem| {
        let text = "The browser could not open Roblox Home with the saved cookie.";
        let detail = match problem {
            Problem::Closed => "The browser was closed.".to_owned(),
            Problem::Failed(text) => text,
        };
        Failure::new("BROWSER_HOME_FAILED", "Roblox Home Could Not Be Opened", text).detail(detail)
    };
    // The cookie is only given to a browser that really reaches Roblox.
    session.open("https://www.roblox.com/robots.txt").map_err(failed)?;
    if !session.url().map_err(failed)?.starts_with("https://www.roblox.com/") {
        let text = "The browser did not reach the secure Roblox website. Try again.";
        return Err(Failure::new("BROWSER_ROBLOX_ORIGIN_UNAVAILABLE", "Roblox Could Not Be Opened", text));
    }
    session.set_cookie(COOKIE, cookie).map_err(failed)?;
    session.open("https://www.roblox.com/home").map_err(failed)?;
    let url = session.url().map_err(failed)?;
    if !is_home(&url) {
        let text = "Roblox redirected the browser away from Home. Check the saved cookie and try again.";
        return Err(Failure::new("BROWSER_HOME_NOT_REACHED", "Roblox Home Could Not Be Opened", text));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_can_have_a_language() {
        for page in ["home", "home/", "home?x=1", "tr/home", "pt-br/home"] {
            assert!(is_home(&format!("https://www.roblox.com/{page}")), "{page}");
        }
        for page in ["login", "tr/login?returnUrl=/home", "nothome", "a/b/home", ""] {
            assert!(!is_home(&format!("https://www.roblox.com/{page}")), "{page}");
        }
        assert!(!is_home("https://example.com/home"));
    }

    #[test]
    fn pages_tell_whether_somebody_is_signed_in() {
        for url in [
            "https://www.roblox.com/home",
            "https://www.roblox.com/users/1/profile?x",
            "https://create.roblox.com/a/create",
        ] {
            assert!(is_signed_in(url), "{url}");
        }
        for url in [
            "https://www.roblox.com/login?returnUrl=/home",
            "https://www.roblox.com/CreateAccount",
            "https://www.roblox.com/",
            "https://example.com/home",
            "https://roblox.com.example.com/home",
            "http://www.roblox.com/home",
            "about:blank",
        ] {
            assert!(!is_signed_in(url), "{url}");
        }
    }

    #[test]
    fn a_password_stays_with_its_account() {
        for (name, user, password, other) in [
            ("Somebody", "somebody", "word", false),
            ("Somebody", "Another", "word", true),
            ("Somebody", "Another", "typed by the user", false),
            ("a@example.com", "Another", "word", false),
            ("+905550000000", "Another", "word", false),
        ] {
            assert_eq!(belongs_to_another(name, "word", user, password), other, "{name} {user}");
        }
    }

    #[test]
    fn the_last_page_of_the_check_is_known() {
        for url in ["https://www.roblox.com/tr/captcha_close?state=a/b", "https://www.roblox.com/captcha_close/"] {
            assert!(ends_check(url), "{url}");
        }
        for url in ["https://www.roblox.com/tr/login?x=captcha_close", "https://example.com/captcha_close", ""] {
            assert!(!ends_check(url), "{url}");
        }
    }

    #[test]
    fn texts_cannot_leave_their_place_in_a_script() {
        let script = fill_script("a'\"b", "x\\\"); alert(1); (\"");
        assert!(script.contains(r#"var name = "a'\"b", word = "x\\\"); alert(1); (\"";"#), "{script}");
    }

    /// Answers every request for a page with the text of `page`, which gets the path.
    fn serve(page: fn(&str) -> &'static str) -> String {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut request = [0; 4096];
                let count = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..count]).into_owned();
                let body = page(request.split(' ').nth(1).unwrap_or_default());
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}", body.len());
                let _ = write!(stream, "{head}\r\nConnection: close\r\n\r\n{body}");
            }
        });
        address
    }

    /// Uses the browser of the development machine. Without one there is nothing to test.
    #[test]
    fn a_restless_login_page_is_filled_in_and_sent_once() {
        const FIELDS: &str = "<input id=login-username><input id=login-password type=password>\
            <button id=login-button onclick='window.sent = (window.sent || 0) + 1'>x</button>";
        // Like Roblox, the first page moves on to the one in the language of the user.
        const FIRST: &str = "<input id=login-username><input id=login-password type=password>\
            <button id=login-button onclick='document.title = 1'>x</button>\
            <script>setTimeout(function() { location.href = '/tr/login'; }, 250);</script>";
        // This one empties its fields when it is done, and has other names.
        const SECOND: &str = "<form onsubmit='window.sent = (window.sent || 0) + 1; return false'>\
            <input autocomplete='username webauthn'><input type=password><button type=submit>x</button></form>\
            <script>setTimeout(function() {\
                document.querySelectorAll('input').forEach(function(field) { field.value = ''; });\
            }, 300);</script>";
        // Neither known names nor a form, a search and an eye in the field, like the newer page of Roblox.
        const NEWER: &str = "<header><input type=text placeholder=search><button>Sign Up</button></header>\
            <div><label>User</label><input id=r1 type=text><label>Password</label><input id=r2 type=password>\
            <button aria-label=eye><svg></svg></button><button id=go disabled>Sign In</button>\
            <button>Google</button><button>Apple</button></div>\
            <script>var go = document.getElementById('go'), one = document.getElementById('r1');\
                document.getElementById('r2').oninput = function() { go.disabled = !(one.value && this.value); };\
                go.onclick = function() { window.sent = (window.sent || 0) + 1; };</script>";
        let program = PathBuf::from("/opt/pw-browsers/chromium");
        if cfg!(windows) || !program.exists() {
            return;
        }
        let address = serve(|path| match path {
            "/login" => FIRST,
            "/tr/login" => SECOND,
            "/plain/login" => FIELDS,
            "/new/login" => NEWER,
            _ => "",
        });
        let browser = Browser { label: "Chromium", program, is_firefox: false };
        let mut session = Session::start(&browser, &["--headless", "--no-sandbox", "--no-proxy-server"]).unwrap();
        for path in ["/login", "/new/login", "/plain/login"] {
            session.open(&format!("{address}{path}")).unwrap();
            let mut filling = Filling::new("a'\"b", "</script>\\");
            for _ in 0..30 {
                filling.look(&mut session).unwrap();
                thread::sleep(Duration::from_millis(100));
            }
            let state = "Array.from(document.querySelectorAll('input:not([placeholder])'))
                .map(function(field) { return field.value; })
                .concat(window.sent)";
            assert_eq!(session.evaluate(state).unwrap(), serde_json::json!(["a'\"b", "</script>\\", 1]), "{path}");
        }
        // What the user writes stays.
        session.run("document.getElementById('login-username').value = 'somebody'").unwrap();
        let mut filling = Filling::new("name", "word");
        filling.look(&mut session).unwrap();
        assert_eq!(session.evaluate("document.getElementById('login-username').value").unwrap(), "somebody");
        assert!(!filling.submitted);
    }

    /// Uses the browser of the development machine. Without one there is nothing to test.
    #[test]
    fn an_overloaded_server_is_asked_again() {
        use std::io::{Read, Write};
        let program = PathBuf::from("/opt/pw-browsers/chromium");
        if cfg!(windows) || !program.exists() {
            return;
        }
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/login", server.local_addr().unwrap());
        thread::spawn(move || {
            let mut asked = 0;
            for mut stream in server.incoming().flatten() {
                let mut request = [0; 4096];
                let count = stream.read(&mut request).unwrap_or(0);
                if !request[..count].starts_with(b"GET /login") {
                    continue;
                }
                asked += 1;
                let (status, kind, body) = match asked {
                    1 => ("503 Service Unavailable", "text/plain", "priority shed"),
                    2 => ("200 OK", "text/plain", "priority shed"),
                    3 => ("200 OK", "text/html", "<input id=login-username>"),
                    _ => ("429 Too Many Requests", "text/plain", "slow down"),
                };
                let size = body.len();
                let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {size}");
                let _ = write!(stream, "{head}\r\nConnection: close\r\n\r\n{body}");
            }
        });
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        let browsers = Browsers::new(folder.path(), store, Settings::new(folder.path()));
        let browser = Browser { label: "Chromium", program, is_firefox: false };
        let mut session = Session::start(&browser, &["--headless", "--no-sandbox", "--no-proxy-server"]).unwrap();
        session.open(&address).unwrap();
        browsers.wait_until_ready(&mut session, &[0, 0, 0]).unwrap();
        assert_eq!(session.evaluate("!!document.getElementById('login-username')").unwrap(), true);
        session.open(&address).unwrap();
        assert_eq!(browsers.wait_until_ready(&mut session, &[0]).unwrap_err().code, "ROBLOX_BUSY");
    }

    /// Uses the browser of the development machine. Without one there is nothing to test.
    #[test]
    fn a_login_counts_on_every_page() {
        use crate::net::testing::{reply, set};
        let program = PathBuf::from("/opt/pw-browsers/chromium");
        if cfg!(windows) || !program.exists() {
            return;
        }
        let address = serve(|_| "<p>charts</p>");
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        let browsers = Browsers::new(folder.path(), store, Settings::new(folder.path()));
        let browser = Browser { label: "Chromium", program, is_firefox: false };
        let mut session = Session::start(&browser, &["--headless", "--no-sandbox", "--no-proxy-server"]).unwrap();
        session.open(&format!("{address}/tr/charts")).unwrap();
        session.set_cookie(COOKIE, "signed in").unwrap();
        // The first answer is too early.
        let asked = std::cell::Cell::new(0);
        set(move |_| {
            asked.set(asked.get() + 1);
            if asked.get() == 1 { reply(401, "") } else { reply(200, r#"{"id": 7, "name": "Somebody"}"#) }
        });
        let mut password = String::new();
        let trace = Trace::new("Chromium", 0, 1);
        assert_eq!(browsers.wait_for_cookie(&mut session, &mut password, None, trace).unwrap(), "signed in");
    }
}
