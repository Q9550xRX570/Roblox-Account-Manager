//! Controls one browser window through the interface browsers have for developers: the DevTools protocol
//! of Chrome and its relatives and WebDriver BiDi of Firefox. Only this computer can reach it.

use std::fs;
use std::io;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

use super::find::Browser;
use crate::core::uuid;

/// Folders of browsers start like this, a random name follows.
const PROFILE: &str = "roblox_login_";
/// Browsers keep one of these files open as long as they run.
const LOCKS: [&str; 2] = ["lockfile", "parent.lock"];
const START: Duration = Duration::from_secs(30);
const ANSWER: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// The user closed the window.
    Closed,
    Failed(String),
}

impl From<tungstenite::Error> for Problem {
    fn from(error: tungstenite::Error) -> Self {
        use tungstenite::Error;
        match error {
            Error::Io(io) if matches!(io.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                Self::Failed("The browser does not answer.".into())
            }
            Error::ConnectionClosed | Error::AlreadyClosed | Error::Io(_) | Error::Protocol(_) => Self::Closed,
            other => Self::Failed(other.to_string()),
        }
    }
}

/// The folder of a browser that is used once.
struct Profile(PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        // The last processes of the browser need a moment to let go of their files.
        for _ in 0..30 {
            match fs::remove_dir_all(&self.0) {
                Ok(()) => return,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        }
    }
}

/// Deletes folders that were left behind because the program or the computer was turned off. The
/// accounts are still signed in there. Folders younger than `age` can belong to a browser that starts.
pub fn delete_leftovers(temporary: &Path, age: Duration) -> usize {
    let entries = fs::read_dir(temporary).into_iter().flatten().flatten();
    let is_leftover = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        let is_own = name.to_str().and_then(|name| name.strip_prefix(PROFILE)).is_some_and(uuid::is_valid);
        // Links are not folders here.
        let is_folder = is_own && entry.file_type().is_ok_and(|kind| kind.is_dir());
        let changed = entry.metadata().and_then(|data| data.modified()).ok();
        is_folder && changed.and_then(|time| time.elapsed().ok()).is_some_and(|passed| passed >= age)
    };
    let mut deleted = 0;
    for folder in entries.filter(is_leftover).map(|entry| entry.path()) {
        // Windows does not delete a file that is open.
        let is_used = LOCKS
            .iter()
            .any(|name| fs::remove_file(folder.join(name)).is_err_and(|error| error.kind() != io::ErrorKind::NotFound));
        deleted += usize::from(!is_used && fs::remove_dir_all(&folder).is_ok());
    }
    deleted
}

pub struct Session {
    socket: WebSocket<TcpStream>,
    child: Child,
    is_firefox: bool,
    /// The tab, and how it is addressed.
    tab: String,
    channel: String,
    number: u64,
    // Deleted after the browser has ended.
    _profile: Profile,
}

impl Session {
    pub fn start(browser: &Browser, more: &[&str]) -> Result<Self, String> {
        let folder = std::env::temp_dir().join(format!("{PROFILE}{}", uuid::new()));
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let profile = Profile(folder);
        let folder = &profile.0;
        let mut command = Command::new(&browser.program);
        command.arg("--remote-debugging-port=0");
        if browser.is_firefox {
            command.arg("--profile").arg(folder).args(["--no-remote", "--new-instance"]);
            command.args(["--width", "500", "--height", "600"]);
        } else {
            let mut argument = std::ffi::OsString::from("--user-data-dir=");
            argument.push(folder);
            command.arg(argument).args(["--no-first-run", "--no-default-browser-check", "--window-size=500,600"]);
        }
        command.args(more).arg("about:blank");
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let connected = wait_for_address(folder, browser.is_firefox, &mut child).and_then(|address| connect(&address));
        let socket = match connected {
            Ok(socket) => socket,
            Err(error) => {
                end(&mut child);
                return Err(error);
            }
        };
        let mut session = Self {
            socket,
            child,
            is_firefox: browser.is_firefox,
            tab: String::new(),
            channel: String::new(),
            number: 0,
            _profile: profile,
        };
        // Dropping the session closes the browser when this fails.
        session.attach().map_err(|problem| match problem {
            Problem::Closed => "The browser was closed.".to_owned(),
            Problem::Failed(text) => text,
        })?;
        Ok(session)
    }

    fn attach(&mut self) -> Result<(), Problem> {
        if self.is_firefox {
            self.call("session.new", json!({"capabilities": {}}))?;
            let tree = self.call("browsingContext.getTree", json!({"maxDepth": 0}))?;
            self.tab = tree["contexts"][0]["context"].as_str().unwrap_or_default().to_owned();
        } else {
            let deadline = Instant::now() + START;
            while self.tab.is_empty() && Instant::now() < deadline {
                self.tab = self.tabs()?.into_iter().next().unwrap_or_default();
                if self.tab.is_empty() {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            let answer = self.call("Target.attachToTarget", json!({"targetId": self.tab, "flatten": true}))?;
            self.channel = answer["sessionId"].as_str().unwrap_or_default().to_owned();
        }
        if self.tab.is_empty() { Err(Problem::Failed("The browser has no window.".into())) } else { Ok(()) }
    }

    /// The pages of all windows.
    fn tabs(&mut self) -> Result<Vec<String>, Problem> {
        if self.is_firefox {
            let tree = self.call("browsingContext.getTree", json!({"maxDepth": 0}))?;
            let tabs = tree["contexts"].as_array().cloned().unwrap_or_default();
            return Ok(tabs.iter().filter_map(|tab| Some(tab["context"].as_str()?.to_owned())).collect());
        }
        let answer = self.call_browser("Target.getTargets", json!({}))?;
        let targets = answer["targetInfos"].as_array().cloned().unwrap_or_default();
        let pages = targets.iter().filter(|target| target["type"] == "page");
        Ok(pages.filter_map(|target| Some(target["targetId"].as_str()?.to_owned())).collect())
    }

    /// Whether the user still has a window of this browser open.
    pub fn is_open(&mut self) -> bool {
        self.tabs().is_ok_and(|tabs| !tabs.is_empty())
    }

    fn call(&mut self, method: &str, parameters: Value) -> Result<Value, Problem> {
        let channel = self.channel.clone();
        self.send(method, parameters, &channel)
    }

    /// For the whole browser instead of the tab.
    fn call_browser(&mut self, method: &str, parameters: Value) -> Result<Value, Problem> {
        self.send(method, parameters, "")
    }

    fn send(&mut self, method: &str, parameters: Value, channel: &str) -> Result<Value, Problem> {
        self.number += 1;
        let mut request = json!({"id": self.number, "method": method, "params": parameters});
        if !channel.is_empty() {
            request["sessionId"] = channel.into();
        }
        self.socket.send(Message::text(request.to_string()))?;
        let deadline = Instant::now() + ANSWER;
        while Instant::now() < deadline {
            let Message::Text(text) = self.socket.read()? else { continue };
            let Ok(mut answer) = serde_json::from_str::<Value>(&text) else { continue };
            // Everything else are events nobody asked for.
            if answer["id"].as_u64() != Some(self.number) {
                continue;
            }
            let text = answer["error"]["message"].as_str().or(answer["message"].as_str());
            if answer.get("error").is_some_and(|error| !error.is_null()) {
                let text = text.unwrap_or("Unknown problem.").to_owned();
                let is_gone = text.contains("Session with given id") || answer["error"] == "no such frame";
                return Err(if is_gone { Problem::Closed } else { Problem::Failed(format!("{method}: {text}")) });
            }
            return Ok(answer["result"].take());
        }
        Err(Problem::Failed("The browser does not answer.".into()))
    }

    /// Puts the window at one of several places next to each other.
    pub fn place(&mut self, index: usize, count: usize) -> Result<(), Problem> {
        if self.is_firefox {
            return Ok(());
        }
        let screen = self.evaluate("[screen.availWidth, screen.availHeight]")?;
        let [width, height] = [0, 1].map(|side| screen[side].as_i64().unwrap_or(1280));
        let columns = count.clamp(1, 3);
        let rows = count.div_ceil(columns).max(1);
        let left = (index % columns) as i64 * (width / columns as i64) + 10;
        let top = (index / columns) as i64 * ((height - 60) / rows as i64) + 10;
        let window = self.call_browser("Browser.getWindowForTarget", json!({"targetId": self.tab}))?;
        let bounds = json!({"left": left, "top": top, "width": 500, "height": 600});
        self.call_browser("Browser.setWindowBounds", json!({"windowId": window["windowId"], "bounds": bounds}))?;
        Ok(())
    }

    /// Opens a page and waits until it is loaded, for some time.
    pub fn open(&mut self, url: &str) -> Result<(), Problem> {
        if self.is_firefox {
            self.call("browsingContext.navigate", json!({"context": self.tab, "url": url, "wait": "none"}))?;
        } else {
            let answer = self.call("Page.navigate", json!({"url": url}))?;
            if let Some(error) = answer["errorText"].as_str().filter(|error| *error != "net::ERR_ABORTED") {
                return Err(Problem::Failed(format!("{url}: {error}")));
            }
        }
        let deadline = Instant::now() + START;
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(150));
            let state = "document.readyState === 'complete' && location.href !== 'about:blank'";
            match self.evaluate(state) {
                Ok(Value::Bool(true)) => return Ok(()),
                Err(Problem::Closed) => return Err(Problem::Closed),
                // The page changes right now.
                _ => {}
            }
        }
        Ok(())
    }

    /// The value of a piece of JavaScript on the page.
    pub fn evaluate(&mut self, script: &str) -> Result<Value, Problem> {
        // As text, so both kinds of browsers answer in the same way.
        let script = format!("JSON.stringify(({script}))");
        let text = if self.is_firefox {
            let target = json!({"context": self.tab});
            let parameters = json!({"expression": script, "target": target, "awaitPromise": false});
            let mut answer = self.call("script.evaluate", parameters)?;
            if answer["type"] != "success" {
                return Err(Problem::Failed(answer["exceptionDetails"]["text"].to_string()));
            }
            answer["result"]["value"].take()
        } else {
            let mut answer = self.call("Runtime.evaluate", json!({"expression": script, "returnByValue": true}))?;
            if !answer["exceptionDetails"].is_null() {
                return Err(Problem::Failed(answer["exceptionDetails"]["exception"]["description"].to_string()));
            }
            answer["result"]["value"].take()
        };
        Ok(text.as_str().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default())
    }

    /// Runs JavaScript that has no result.
    pub fn run(&mut self, script: &str) -> Result<(), Problem> {
        self.evaluate(&format!("(function() {{ {script}\n }})() === undefined")).map(drop)
    }

    pub fn url(&mut self) -> Result<String, Problem> {
        Ok(self.evaluate("location.href")?.as_str().unwrap_or_default().to_owned())
    }

    /// A cookie of the Roblox website.
    pub fn cookie(&mut self, name: &str) -> Result<Option<String>, Problem> {
        let (answer, is_firefox) = if self.is_firefox {
            let partition = json!({"type": "context", "context": self.tab});
            let parameters = json!({"filter": {"name": name}, "partition": partition});
            (self.call("storage.getCookies", parameters)?, true)
        } else {
            (self.call("Network.getCookies", json!({"urls": ["https://www.roblox.com/"]}))?, false)
        };
        let cookies = answer["cookies"].as_array().cloned().unwrap_or_default();
        let is_wanted = |cookie: &&Value| {
            let domain = cookie["domain"].as_str().unwrap_or_default().trim_start_matches('.');
            cookie["name"] == name && (domain == "roblox.com" || domain.ends_with(".roblox.com"))
        };
        let value = |cookie: &Value| {
            let value = if is_firefox { &cookie["value"]["value"] } else { &cookie["value"] };
            value.as_str().filter(|value| !value.is_empty()).map(str::to_owned)
        };
        Ok(cookies.iter().find(is_wanted).and_then(value))
    }

    /// Signs the browser in with a cookie.
    pub fn set_cookie(&mut self, name: &str, value: &str) -> Result<(), Problem> {
        if self.is_firefox {
            let cookie = json!({
                "name": name,
                "value": {"type": "string", "value": value},
                "domain": ".roblox.com",
                "path": "/",
                "secure": true,
                "httpOnly": true,
            });
            return self.call("storage.setCookie", json!({"cookie": cookie})).map(drop);
        }
        let cookie = json!({
            "name": name, "value": value, "domain": ".roblox.com", "path": "/", "secure": true, "httpOnly": true,
        });
        let answer = self.call("Network.setCookie", cookie)?;
        if answer["success"] == false {
            return Err(Problem::Failed("The browser refused the cookie.".into()));
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let method = if self.is_firefox { "browser.close" } else { "Browser.close" };
        let _ = self.socket.get_ref().set_read_timeout(Some(Duration::from_secs(2)));
        let _ = self.call_browser(method, json!({}));
        end(&mut self.child);
    }
}

/// Gives a browser some time to end by itself.
fn end(child: &mut Child) {
    for _ in 0..30 {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The browser writes into its folder where it can be reached.
fn wait_for_address(folder: &Path, is_firefox: bool, child: &mut Child) -> Result<String, String> {
    let deadline = Instant::now() + START;
    let mut ended_at = None;
    while Instant::now() < deadline {
        let address = if is_firefox {
            let text = fs::read(folder.join("WebDriverBiDiServer.json")).unwrap_or_default();
            let server: Value = serde_json::from_slice(&text).unwrap_or_default();
            server["ws_port"].as_u64().map(|port| format!("127.0.0.1:{port}/session"))
        } else {
            let text = fs::read_to_string(folder.join("DevToolsActivePort")).unwrap_or_default();
            let mut lines = text.lines();
            let parts = lines.next().zip(lines.next());
            parts.map(|(port, path)| format!("127.0.0.1:{}{}", port.trim(), path.trim()))
        };
        if let Some(address) = address {
            return Ok(address);
        }
        // Firefox can start itself again and end the first process.
        if let Ok(Some(status)) = child.try_wait() {
            let at = *ended_at.get_or_insert_with(Instant::now);
            if !is_firefox || at.elapsed() > Duration::from_secs(10) {
                return Err(format!("The browser ended right after the start ({status})."));
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("The browser did not answer in time.".into())
}

fn connect(address: &str) -> Result<WebSocket<TcpStream>, String> {
    let place = address.split('/').next().unwrap_or_default();
    let stream = TcpStream::connect(place).map_err(|error| error.to_string())?;
    stream.set_read_timeout(Some(ANSWER)).map_err(|error| error.to_string())?;
    let (socket, _) = tungstenite::client(format!("ws://{address}"), stream).map_err(|error| error.to_string())?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_ended_browsers_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let create = |name: &str| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.join("Default")).unwrap();
            fs::write(path.join("Default/Cookies"), "secret").unwrap();
            path
        };
        let [ended, used] = [0, 1].map(|_| create(&format!("{PROFILE}{}", uuid::new())));
        let others = [create("roblox_login_mine"), create("something else")];
        fs::write(ended.join("parent.lock"), "").unwrap();
        // Deleting a folder like a file fails, as deleting an open file does on Windows.
        fs::create_dir(used.join("lockfile")).unwrap();
        assert_eq!(delete_leftovers(folder.path(), Duration::from_secs(60)), 0);
        assert_eq!(delete_leftovers(folder.path(), Duration::ZERO), 1);
        assert!(!ended.exists());
        assert!(used.join("Default/Cookies").exists());
        assert!(others.iter().all(|path| path.exists()));
    }

    /// Uses the browser of the development machine. Without one there is nothing to test.
    #[test]
    fn a_real_browser_can_be_controlled() {
        let program = PathBuf::from("/opt/pw-browsers/chromium");
        if cfg!(windows) || !program.exists() {
            return;
        }
        let browser = Browser { label: "Chromium", program, is_firefox: false };
        let mut session = Session::start(&browser, &["--headless", "--no-sandbox"]).unwrap();
        let folder = session._profile.0.clone();
        session.open("data:text/html,<input id=a value=1>").unwrap();
        assert_eq!(session.evaluate("document.getElementById('a').value").unwrap(), "1");
        session.run("document.getElementById('a').value = 'x\\'y'; // comment").unwrap();
        assert_eq!(session.evaluate("document.getElementById('a').value").unwrap(), "x'y");
        assert!(matches!(session.evaluate("nothing.here"), Err(Problem::Failed(_))));
        assert!(session.url().unwrap().starts_with("data:text/html"));
        session
            .open(
                "data:text/html,<input id=login-username><input id=login-password>\
                 <button id=login-button onclick='window.clicked=1'>x</button>",
            )
            .unwrap();
        session.run(&super::super::login_script("a'\"b", "</script>\\", false)).unwrap();
        thread::sleep(Duration::from_millis(500));
        assert_eq!(session.evaluate("window.clicked || 0").unwrap(), 0, "only filled in");
        session.run(&super::super::login_script("a'\"b", "</script>\\", true)).unwrap();
        thread::sleep(Duration::from_millis(900));
        let values = "['login-username', 'login-password']
            .map(function(id) { return document.getElementById(id).value; }).concat(window.clicked)";
        assert_eq!(session.evaluate(values).unwrap(), json!(["a'\"b", "</script>\\", 1]));
        session.set_cookie("test", "secret").unwrap();
        assert_eq!(session.cookie("test").unwrap().as_deref(), Some("secret"));
        assert_eq!(session.cookie("other").unwrap(), None);
        session.place(1, 2).unwrap();
        assert!(session.is_open());
        assert!(folder.exists());
        drop(session);
        assert!(!folder.exists());
    }
}
