//! HTTP requests. One connection pool for the whole program, certificates are checked
//! by the operating system and the Windows proxy settings apply.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError};
use std::time::Duration;

use serde_json::Value;
use ureq::http;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::say;

const LARGEST_REPLY: u64 = 64 << 20;
/// The cookie Roblox signs people in with.
pub const ROBLOX_COOKIE: &str = ".ROBLOSECURITY";
/// How every one of them begins.
pub const COOKIE_START: &str = "_|WARNING:-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    Timeout(String),
    /// No connection to the server.
    Unreachable(String),
    Other(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Timeout(text) | Self::Unreachable(text) | Self::Other(text)) = self;
        f.write_str(text)
    }
}

impl std::error::Error for NetError {}

impl From<ureq::Error> for NetError {
    fn from(error: ureq::Error) -> Self {
        use std::io::ErrorKind;
        let text = error.to_string();
        match error {
            ureq::Error::Timeout(_) => Self::Timeout(text),
            ureq::Error::Io(io) if io.kind() == ErrorKind::TimedOut => Self::Timeout(text),
            ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
                Self::Unreachable(text)
            }
            _ => Self::Other(text),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Patch,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    pub timeout: Duration,
}

/// A complete answer. Every HTTP status counts as an answer.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub headers: http::HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        self.status == 200
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok().filter(|value| !value.is_empty())
    }

    /// How long the server wants to be left alone.
    pub fn retry_after(&self) -> Option<Duration> {
        Duration::try_from_secs_f64(self.header("Retry-After")?.trim().parse().ok()?).ok()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Result<Value, NetError> {
        serde_json::from_slice(&self.body)
            .map_err(|error| NetError::Other(format!("The answer is not valid JSON: {error}")))
    }
}

/// Gets the old and the new cookie. Answers `false` when it does not listen any more.
type Watcher = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

fn watchers() -> std::sync::MutexGuard<'static, Vec<Watcher>> {
    static WATCHERS: Mutex<Vec<Watcher>> = Mutex::new(Vec::new());
    WATCHERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Roblox renews the cookie of an account from time to time, with any answer, and refuses the old one some time
/// later. Whoever saves cookies has to listen here.
pub fn watch_cookies(watcher: impl Fn(&str, &str) -> bool + Send + Sync + 'static) {
    watchers().push(Arc::new(watcher));
}

/// The new cookie in an answer, if there is one. An empty one only deletes the old one in a browser.
fn renewed_cookie(headers: &http::HeaderMap) -> Option<&str> {
    let cookies = headers.get_all("set-cookie").iter().filter_map(|value| value.to_str().ok());
    let pairs = cookies.filter_map(|cookie| cookie.split(';').next()?.split_once('='));
    let values = pairs.filter(|(name, _)| name.trim() == ROBLOX_COOKIE).map(|(_, value)| value.trim());
    values.filter(|value| !value.is_empty()).last()
}

fn tell_watchers(old: &str, new: &str) {
    if !new.starts_with(COOKIE_START) {
        static ONCE: Once = Once::new();
        return ONCE.call_once(|| say!("[WARNING] Roblox has sent a cookie of an unknown kind, it was not saved."));
    }
    // They write files, so nobody else waits for them.
    let listening = watchers().clone();
    for watcher in listening {
        if !watcher(old, new) {
            watchers().retain(|other| !Arc::ptr_eq(other, &watcher));
        }
    }
}

/// An answer that is read piece by piece.
pub struct Download {
    pub status: u16,
    pub size: Option<u64>,
    pub reader: Box<dyn Read + Send>,
}

impl Download {
    /// Writes everything into a file. `progress` gets the finished part, from 0 to 1, when
    /// the size is known.
    pub fn save(mut self, path: &Path, progress: impl Fn(f64)) -> io::Result<()> {
        let mut file = File::create(path)?;
        let mut buffer = vec![0; 1 << 16];
        let mut done = 0;
        loop {
            let count = self.reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            file.write_all(&buffer[..count])?;
            done += count as u64;
            if let Some(size) = self.size.filter(|size| *size > 0) {
                progress((done as f64 / size as f64).min(1.0));
            }
        }
        if self.size.is_some_and(|size| size != done) {
            let message = "The download was interrupted before it finished.";
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, message));
        }
        file.sync_all()
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(crypto())
            .build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_idle_age(Duration::from_secs(30))
            .build()
            .new_agent()
    })
}

// The replacement needs a C library, and none of the servers asks for the algorithms
// that are missing here.
#[allow(deprecated)]
fn crypto() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

impl Request {
    fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
            timeout: Duration::from_secs(5),
        }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::Get, url)
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self::new(Method::Post, url)
    }

    pub fn patch(url: impl Into<String>) -> Self {
        Self::new(Method::Patch, url)
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    /// Signs in with a Roblox security cookie.
    pub fn cookie(self, cookie: &str) -> Self {
        self.header("Cookie", format!("{ROBLOX_COOKIE}={cookie}"))
    }

    /// The cookie this request signs in with, when it goes to Roblox. Accounts can also have none.
    fn roblox_cookie(&self) -> Option<String> {
        let host = self.url.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
        let (_, cookie) = self.headers.iter().find(|(name, _)| *name == "Cookie")?;
        let cookie = cookie.strip_prefix(ROBLOX_COOKIE)?.strip_prefix('=').filter(|cookie| !cookie.is_empty())?;
        (host == "roblox.com" || host.ends_with(".roblox.com")).then(|| cookie.to_owned())
    }

    pub fn json(mut self, body: &Value) -> Self {
        self.body = body.to_string().into_bytes();
        self.header("Content-Type", "application/json")
    }

    pub fn timeout(mut self, seconds: u64) -> Self {
        self.timeout = Duration::from_secs(seconds);
        self
    }

    fn start(self, whole: bool) -> Result<http::Response<ureq::Body>, NetError> {
        let method = match self.method {
            Method::Get => http::Method::GET,
            Method::Post => http::Method::POST,
            Method::Patch => http::Method::PATCH,
        };
        let mut request = http::Request::builder().method(method).uri(&self.url);
        for (name, value) in &self.headers {
            request = request.header(*name, value);
        }
        let request = request
            .body(self.body)
            .map_err(|error| NetError::Other(format!("The request is not valid: {error}")))?;
        let config = agent().configure_request(request).timeout_connect(Some(self.timeout));
        let config = if whole {
            config.timeout_global(Some(self.timeout))
        } else {
            config.timeout_recv_response(Some(self.timeout)).timeout_per_read(Some(self.timeout))
        };
        Ok(agent().run(config.build())?)
    }

    pub fn send(self) -> Result<Reply, NetError> {
        let cookie = self.roblox_cookie();
        let reply = self.exchange()?;
        if let (Some(old), Some(new)) = (cookie, renewed_cookie(&reply.headers))
            && old != new
        {
            tell_watchers(&old, new);
        }
        Ok(reply)
    }

    fn exchange(self) -> Result<Reply, NetError> {
        #[cfg(test)]
        if let Some(reply) = testing::answer(&self) {
            return reply;
        }
        let (parts, mut body) = self.start(true)?.into_parts();
        let body = body.with_config().limit(LARGEST_REPLY).read_to_vec()?;
        Ok(Reply { status: parts.status.as_u16(), headers: parts.headers, body })
    }

    /// For big files, the timeout applies to every read.
    pub fn download(self) -> Result<Download, NetError> {
        #[cfg(test)]
        if let Some(reply) = testing::answer(&self) {
            return reply.map(|reply| Download {
                status: reply.status,
                size: Some(reply.body.len() as u64),
                reader: Box::new(std::io::Cursor::new(reply.body)),
            });
        }
        let (parts, body) = self.start(false)?.into_parts();
        Ok(Download {
            status: parts.status.as_u16(),
            size: body.content_length(),
            reader: Box::new(body.into_with_config().limit(u64::MAX).reader()),
        })
    }
}

/// Lets tests answer requests of their own thread. Without an answer only this computer can be reached.
#[cfg(test)]
pub mod testing {
    use std::cell::RefCell;

    use super::*;

    type Answer = Box<dyn FnMut(&Request) -> Result<Reply, NetError>>;

    thread_local! {
        static ANSWER: RefCell<Option<Answer>> = const { RefCell::new(None) };
    }

    pub fn set(answer: impl FnMut(&Request) -> Result<Reply, NetError> + 'static) {
        ANSWER.with(|slot| *slot.borrow_mut() = Some(Box::new(answer)));
    }

    pub fn answer(request: &Request) -> Option<Result<Reply, NetError>> {
        let answered = ANSWER.with(|slot| slot.borrow_mut().as_mut().map(|answer| answer(request)));
        let is_local = request.url.starts_with("http://127.0.0.1");
        answered.or_else(|| (!is_local).then(|| Err(NetError::Unreachable("Tests stay offline".into()))))
    }

    pub fn reply(status: u16, body: &str) -> Result<Reply, NetError> {
        Ok(Reply { status, body: body.into(), ..Reply::default() })
    }

    pub fn reply_with(status: u16, name: &'static str, value: &str) -> Result<Reply, NetError> {
        let mut reply = Reply { status, ..Reply::default() };
        reply.headers.insert(name, value.parse().unwrap());
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn tests_stay_offline() {
        let error = Request::get("https://example.com/").send().unwrap_err();
        assert!(matches!(error, NetError::Unreachable(text) if text == "Tests stay offline"));
    }

    #[test]
    fn a_renewed_cookie_is_told() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let list = told.clone();
        // Other tests have their own cookies. After the last one nobody listens any more.
        watch_cookies(move |old, new| {
            if old.starts_with("renewal test") {
                list.lock().unwrap().push(format!("{old} -> {new}"));
            }
            old != "renewal test, the last"
        });
        let ask = |url: &str, cookie: &str, answers: &[&str]| {
            let answers: Vec<String> = answers.iter().map(|answer| (*answer).to_owned()).collect();
            testing::set(move |_| {
                let mut reply = Reply { status: 200, ..Reply::default() };
                for answer in &answers {
                    reply.headers.append("set-cookie", answer.parse().unwrap());
                }
                Ok(reply)
            });
            Request::get(url).cookie(cookie).send().unwrap();
            std::mem::take(&mut *told.lock().unwrap())
        };
        let page = "https://users.roblox.com/v1/users/authenticated";
        let new = ".ROBLOSECURITY=_|WARNING:-x|_new; domain=.roblox.com; path=/; secure; HttpOnly";
        assert_eq!(ask(page, "renewal test", &["GuestData=1; path=/", new]), ["renewal test -> _|WARNING:-x|_new"]);
        assert!(ask(page, "_|WARNING:-x|_new", &[new]).is_empty(), "it is the same one");
        for answer in [".ROBLOSECURITY=; expires=Mon, 01-Jan-1990 00:00:00 GMT", ".ROBLOSECURITY=x", "a=_|WARNING:-"] {
            assert!(ask(page, "renewal test", &[answer]).is_empty(), "{answer}");
        }
        // Only Roblox can renew a cookie.
        for other in ["https://example.com/", "http://users.roblox.com/", "https://roblox.com.example.com/"] {
            assert!(ask(other, "renewal test", &[new]).is_empty(), "{other}");
        }
        assert_eq!(Request::get(page).cookie("").roblox_cookie(), None, "it would reach all accounts without one");
        assert_eq!(ask(page, "renewal test, the last", &[new]).len(), 1);
        assert!(ask(page, "renewal test", &[new]).is_empty(), "nobody listens any more");
    }

    /// Answers one request with the given text and returns what was asked.
    fn serve(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/path?x=1", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let count = stream.read(&mut buffer).unwrap();
                asked.extend_from_slice(&buffer[..count]);
                let text = String::from_utf8_lossy(&asked).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let length = head
                    .lines()
                    .find_map(|line| line.to_lowercase().strip_prefix("content-length: ")?.parse().ok())
                    .unwrap_or(0);
                if body.len() >= length {
                    stream.write_all(answer.as_bytes()).unwrap();
                    return text;
                }
            }
        });
        (url, thread)
    }

    #[test]
    fn error_statuses_are_answers() {
        let (url, server) =
            serve("HTTP/1.1 403 Forbidden\r\nX-Csrf-Token: abc\r\nContent-Length: 2\r\n\r\n{}");
        let reply = Request::post(url).cookie("secret").json(&serde_json::json!({"a": "ü"})).send().unwrap();
        assert_eq!((reply.status, reply.header("x-csrf-token")), (403, Some("abc")));
        assert_eq!(reply.json(), Ok(serde_json::json!({})));
        let asked = server.join().unwrap().to_lowercase();
        assert!(asked.starts_with("post /path?x=1 http/1.1\r\n"), "{asked}");
        assert!(asked.contains("cookie: .roblosecurity=secret\r\n"), "{asked}");
        assert!(asked.contains("content-type: application/json\r\n") && asked.ends_with(r#"{"a":"ü"}"#));
    }

    #[test]
    fn problems_are_told_apart() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let error = Request::get(format!("http://{closed}/")).send().unwrap_err();
        assert!(matches!(error, NetError::Unreachable(_)), "{error:?}");
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut request = Request::get(format!("http://{}/", silent.local_addr().unwrap()));
        request.timeout = Duration::from_millis(80);
        assert!(matches!(request.send(), Err(NetError::Timeout(_))));
        let error = Request::get("http://127.0.0.1/").cookie("line\nbreak").send().unwrap_err();
        assert!(matches!(error, NetError::Other(_)), "{error:?}");
    }
}
