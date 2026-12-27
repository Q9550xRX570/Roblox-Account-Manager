//! Lets other programs on this computer control the accounts.
//!
//! Commands: `Ping`, `AccountList`, `Add <cookie>…`, `Launch <account> <place> [private server] [job]`,
//! `JoinUser <account> <user>`, `AutoRejoin <start|stop> <account>` and `GetStatus`. With a password every
//! message starts with `AUTH <password> | `.

use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message};

use super::auto_rejoin::AutoRejoin;
use super::clients::{self, Owners};
use super::cookies;
use super::launching::LaunchService;
use crate::accounts::AccountStore;
use crate::core::{Settings, Stop};
use crate::roblox::api;
use crate::roblox::launch::Destination;
use crate::say;

pub const PORT: i64 = 7963;
const PASSWORD: &str = "websocket_password";
/// How long a wrong password counts.
const LOCKOUT: Duration = Duration::from_secs(60);
/// How often a quiet connection looks whether it should end.
const PAUSE: Duration = Duration::from_millis(250);
const COMMANDS: [&str; 7] = ["AccountList", "Add", "AutoRejoin", "GetStatus", "JoinUser", "Launch", "Ping"];
const COOKIE_START: &str = "_|WARNING:-";

pub struct WebSocketServer {
    store: Arc<AccountStore>,
    settings: Settings,
    launcher: Arc<LaunchService>,
    auto_rejoin: Arc<AutoRejoin>,
    owners: Arc<Owners>,
    refresh: Box<dyn Fn() + Send + Sync>,
    failures: Mutex<VecDeque<Instant>>,
    running: Mutex<Option<Stop>>,
}

fn error(text: impl Into<String>) -> Value {
    json!({"ok": false, "error": text.into()})
}

fn result(action: &str, values: Value) -> Value {
    let mut content = Map::new();
    content.insert("action".into(), action.into());
    if let Value::Object(values) = values {
        content.extend(values);
    }
    json!({"ok": true, "result": content})
}

/// Splits a command like a shell does. Quotes that do not end are normal characters.
fn words(text: &str) -> Vec<String> {
    let simple = || text.split_whitespace().map(str::to_owned).collect();
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut chars = text.chars();
    while let Some(letter) = chars.next() {
        match (quote, letter) {
            (Some(open), _) if letter == open => quote = None,
            (Some('"'), '\\') => {
                let Some(next) = chars.next() else { return simple() };
                let word = word.get_or_insert_default();
                if !matches!(next, '"' | '\\') {
                    word.push('\\');
                }
                word.push(next);
            }
            (Some(_), _) => word.get_or_insert_default().push(letter),
            (None, '"' | '\'') => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            (None, '\\') => match chars.next() {
                Some(next) => word.get_or_insert_default().push(next),
                None => return simple(),
            },
            (None, _) if letter.is_whitespace() => words.extend(word.take()),
            (None, _) => word.get_or_insert_default().push(letter),
        }
    }
    if quote.is_some() {
        return simple();
    }
    words.extend(word);
    words
}

fn split_cookies(text: &str) -> Vec<String> {
    if text.contains(COOKIE_START) {
        let parts = text.split(COOKIE_START).map(str::trim).filter(|part| !part.is_empty());
        return parts.map(|part| format!("{COOKIE_START}{part}")).collect();
    }
    text.split_whitespace().map(str::to_owned).collect()
}

/// Compares without telling by the time how much is right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

impl WebSocketServer {
    pub fn new(
        store: Arc<AccountStore>,
        settings: Settings,
        launcher: Arc<LaunchService>,
        auto_rejoin: Arc<AutoRejoin>,
        owners: Arc<Owners>,
        refresh: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            store,
            settings,
            launcher,
            auto_rejoin,
            owners,
            refresh: Box::new(refresh),
            failures: Mutex::default(),
            running: Mutex::default(),
        }
    }

    /// The password other programs have to send.
    pub fn password(store: &AccountStore) -> String {
        store.secure_setting(PASSWORD).and_then(|password| Some(password.as_str()?.to_owned())).unwrap_or_default()
    }

    pub fn set_password(store: &AccountStore, password: &str) -> crate::core::Outcome {
        store.set_secure_setting(PASSWORD, Some(password.into()))
    }

    /// Starts or stops the server, whatever the settings say.
    pub fn update(self: &Arc<Self>) {
        self.stop();
        if self.settings.flag("websocket_enabled", false) && self.settings.flag("developer_mode", false) {
            self.start();
        }
    }

    fn start(self: &Arc<Self>) {
        let port = self.settings.integer("websocket_port", PORT, 1..=65535) as u16;
        let listener = match self.listen(port) {
            Ok(listener) => listener,
            Err(error) => return say!("[ERROR] WebSocket server failed on port {port}: {error}"),
        };
        let stop = Stop::new();
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = Some(stop.clone());
        let server = self.clone();
        let work = move || {
            say!("[INFO] WebSocket server started at ws://localhost:{port}");
            while !stop.is_stopped() {
                match listener.accept() {
                    Ok((stream, _)) => server.welcome(stream, &stop),
                    Err(_) => _ = stop.wait(Duration::from_millis(50)),
                }
            }
            say!("[INFO] WebSocket server stopped");
        };
        if let Err(error) = thread::Builder::new().name("websocket".into()).spawn(work) {
            say!("[ERROR] The WebSocket server could not start: {error}");
        }
    }

    /// Only programs on this computer can connect.
    fn listen(&self, port: u16) -> io::Result<TcpListener> {
        let mut tries = 10;
        loop {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(listener) => {
                    listener.set_nonblocking(true)?;
                    return Ok(listener);
                }
                // The server that was stopped right before needs a moment.
                Err(error) if error.kind() == io::ErrorKind::AddrInUse && tries > 0 => {
                    tries -= 1;
                    thread::sleep(Duration::from_millis(20));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub fn stop(&self) {
        if let Some(stop) = self.running.lock().unwrap_or_else(PoisonError::into_inner).take() {
            stop.stop();
        }
    }

    fn welcome(self: &Arc<Self>, stream: TcpStream, stop: &Stop) {
        let (server, stop) = (self.clone(), stop.clone());
        let work = move || {
            if let Err(error) = server.serve(stream, &stop)
                && !matches!(error, Error::ConnectionClosed | Error::Protocol(_))
            {
                say!("[ERROR] WebSocket client error: {error}");
            }
        };
        let _ = thread::Builder::new().name("websocket-client".into()).spawn(work);
    }

    /// Pages in a browser send where they come from, other programs do not.
    fn allows(&self, origin: Option<&[u8]>) -> bool {
        let Some(origin) = origin else { return true };
        let allowed = self.settings.get("websocket_allowed_origins");
        let allowed = allowed.as_ref().and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        allowed.iter().filter_map(Value::as_str).any(|allowed| allowed.trim().as_bytes() == origin)
    }

    fn serve(&self, stream: TcpStream, stop: &Stop) -> Result<(), Error> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        #[allow(clippy::result_large_err)]
        let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            if self.allows(request.headers().get("Origin").map(|origin| origin.as_bytes())) {
                return Ok(response);
            }
            let mut refusal = ErrorResponse::new(Some("This origin is not allowed.\n".into()));
            *refusal.status_mut() = StatusCode::FORBIDDEN;
            Err(refusal)
        };
        let config = WebSocketConfig::default().max_message_size(Some(1 << 20)).max_frame_size(Some(1 << 20));
        let Ok(mut socket) = tungstenite::accept_hdr_with_config(stream, check, Some(config)) else {
            return Ok(());
        };
        socket.get_ref().set_read_timeout(Some(PAUSE))?;
        loop {
            if stop.is_stopped() {
                let _ = socket.close(None);
                return socket.flush();
            }
            let text = match socket.read() {
                Ok(Message::Text(text)) => text.to_string(),
                Ok(Message::Binary(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
                Ok(_) => continue,
                Err(Error::Io(error)) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let longest = self.settings.integer("websocket_max_message_length", 4096, 0..=1 << 20) as usize;
            let answer = if longest > 0 && text.chars().count() > longest {
                error(format!("Message too long (max {longest} chars)"))
            } else {
                self.execute(&text)
            };
            socket.send(Message::text(answer.to_string()))?;
        }
    }

    pub fn execute(&self, message: &str) -> Value {
        let command = match self.authorize(message.trim()) {
            Ok(command) => command.trim(),
            Err(text) => return error(text),
        };
        let words = words(command);
        let Some(action) = words.first() else { return error("Empty command") };
        let word = |index: usize| words.get(index).map(|word| word.trim()).unwrap_or_default();
        match action.to_lowercase().as_str() {
            "ping" => json!({"ok": true, "result": "Pong"}),
            "accountlist" => {
                let mut names = self.store.names();
                names.sort();
                result("AccountList", json!({"accounts": names, "count": names.len()}))
            }
            "add" => self.add(command.get(3..).unwrap_or_default().trim()),
            "launch" if words.len() < 3 => error("Usage: Launch <account> <place_id> [private_server] [job_id]"),
            "launch" => self.launch(&words[1], word(2), word(3), word(4)),
            "joinuser" if words.len() < 3 => error("Usage: JoinUser <account> <target_username>"),
            "joinuser" => self.join_user(&words[1], &words[2]),
            "autorejoin" if words.len() < 3 => error("Usage: AutoRejoin <start|stop> <account>"),
            "autorejoin" => self.rejoin(&words[1].to_lowercase(), &words[2]),
            "getstatus" => self.status(),
            _ => json!({"ok": false, "error": "Unknown command", "supported": COMMANDS}),
        }
    }

    /// Takes the password off a message.
    fn authorize<'a>(&self, message: &'a str) -> Result<&'a str, &'static str> {
        const FORMAT: &str = "Auth format: AUTH <password> | <command>";
        if !self.settings.flag("websocket_require_password", false) {
            return Ok(message);
        }
        let expected = Self::password(&self.store);
        if expected.is_empty() {
            return Err("Password required but not configured in Developer settings");
        }
        let (login, command) = message.split_once('|').ok_or(FORMAT)?;
        let login = words(login);
        if login.len() < 2 || !login[0].eq_ignore_ascii_case("auth") {
            return Err(FORMAT);
        }
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        failures.retain(|time| time.elapsed() < LOCKOUT);
        let limit = self.settings.integer("websocket_max_auth_failures", 10, 0..=i64::MAX) as usize;
        if limit > 0 && failures.len() >= limit {
            return Err("Too many failed attempts. Try again later.");
        }
        if !same(&login[1..].join(" "), &expected) {
            failures.push_back(Instant::now());
            return Err("Authentication failed");
        }
        Ok(command)
    }

    fn add(&self, text: &str) -> Value {
        if text.is_empty() {
            return error("Usage: Add <cookie> [cookie2 ...]");
        }
        let cookies = split_cookies(text);
        let most = self.settings.integer("websocket_max_add_cookies", 25, 1..=i64::MAX) as usize;
        if cookies.len() > most {
            return error(format!("Too many cookies (max {most})"));
        }
        let (mut imported, mut failed) = (Vec::new(), Vec::new());
        for (index, cookie) in cookies.iter().enumerate() {
            if cookie.len() > 4096 {
                failed.push(json!({"index": index, "error": "Cookie too long"}));
                continue;
            }
            match cookies::import(&self.store, cookie) {
                Ok(username) => imported.push(username),
                Err(failure) => {
                    failed.push(json!({"index": index, "error": failure.message, "code": failure.code}));
                }
            }
        }
        if imported.is_empty() {
            return json!({"ok": false, "error": "Failed to import any accounts", "failed": failed});
        }
        (self.refresh)();
        say!("[SUCCESS] WebSocket: imported {} account(s)", imported.len());
        let counts = json!({
            "imported": imported,
            "imported_count": imported.len(),
            "failed_count": failed.len(),
        });
        let mut answer = result("Add", counts);
        answer["failed"] = failed.into();
        answer
    }

    fn start_client(&self, account: &str, target: &Destination) -> Result<(), Value> {
        match self.launcher.launch(account, target) {
            Ok(_) => Ok(()),
            Err(failure) => Err(json!({
                "ok": false,
                "error": failure.message,
                "code": failure.code,
                "detail": failure.detail,
            })),
        }
    }

    fn launch(&self, account: &str, place_id: &str, private_server: &str, job_id: &str) -> Value {
        if !self.store.contains(account) {
            return error(format!("Account not found: {account}"));
        }
        if place_id.is_empty() || !place_id.bytes().all(|letter| letter.is_ascii_digit()) {
            return error("place_id must be numeric");
        }
        let target = Destination {
            place_id: place_id.into(),
            private_server: private_server.into(),
            job_id: job_id.into(),
        };
        if let Err(answer) = self.start_client(account, &target) {
            return answer;
        }
        say!("[SUCCESS] WebSocket: launched {account} in place {place_id}");
        let values =
            json!({"account": account, "place_id": place_id, "private_server": private_server, "job_id": job_id});
        result("Launch", values)
    }

    fn join_user(&self, account: &str, user: &str) -> Value {
        let Some(record) = self.store.get(account) else {
            return error(format!("Account not found: {account}"));
        };
        let Some(user_id) = api::user_id_of(user) else {
            return error(format!("Roblox user not found: {user}"));
        };
        if record.cookie.is_empty() {
            return error(format!("No cookie for account: {account}"));
        }
        let Some(presence) = api::presence(user_id, &record.cookie) else {
            return error("Failed to fetch player presence");
        };
        if !presence.in_game {
            let text = format!("{user} is not currently in a game");
            let place = if presence.last_location.is_empty() { "Unknown" } else { &presence.last_location };
            return json!({"ok": false, "error": text, "status": place});
        }
        let Some(place_id) = presence.place_id.map(|place| place.to_string()) else {
            return error("Missing place_id in presence data");
        };
        let job_id = presence.game_id.unwrap_or_default();
        let target =
            Destination { place_id: place_id.clone(), private_server: String::new(), job_id: job_id.clone() };
        if let Err(answer) = self.start_client(account, &target) {
            return answer;
        }
        say!("[SUCCESS] WebSocket: {account} joined {user} in place {place_id}");
        let values = json!({"account": account, "target_user": user, "place_id": place_id, "job_id": job_id});
        result("JoinUser", values)
    }

    fn rejoin(&self, mode: &str, account: &str) -> Value {
        if !self.store.contains(account) {
            return error(format!("Account not found: {account}"));
        }
        match mode {
            "start" if self.auto_rejoin.config(account).is_none() => {
                return error(format!("No auto-rejoin config for: {account}"));
            }
            "start" => self.auto_rejoin.start(account),
            "stop" => self.auto_rejoin.stop(account),
            _ => return error("mode must be 'start' or 'stop'"),
        }
        (self.refresh)();
        result("AutoRejoin", json!({"mode": mode, "account": account}))
    }

    fn status(&self) -> Value {
        let mut running = clients::recent();
        running.sort_by_key(|client| client.identity.pid);
        let owners = self.owners.of(&running);
        let describe = |client: &crate::platform::process::Running| {
            let pid = client.identity.pid;
            let Some(user_id) = owners.get(&pid) else { return json!({"pid": pid, "username": null}) };
            let accounts = self.store.accounts();
            let known = accounts.iter().find(|account| account.user_id == *user_id);
            let username = known
                .map(|account| account.username.clone())
                .or_else(|| api::username_of(user_id.parse().ok()?));
            json!({"pid": pid, "username": username, "user_id": user_id})
        };
        json!({"ok": true, "action": "GetStatus", "result": running.iter().map(describe).collect::<Vec<_>>()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::store::testing::store;

    fn server(folder: &std::path::Path, password: Option<&str>) -> Arc<WebSocketServer> {
        let store = store(folder);
        let settings = Settings::new(folder);
        if let Some(password) = password {
            settings.save("websocket_require_password", true).unwrap();
            if !password.is_empty() {
                WebSocketServer::set_password(&store, password).unwrap();
            }
        }
        let launcher = Arc::new(LaunchService::new(store.clone(), settings.clone()));
        let owners = Arc::new(Owners::new(store.clone()));
        let rejoin =
            AutoRejoin::open(folder, store.clone(), settings.clone(), launcher.clone(), owners.clone(), || {});
        Arc::new(WebSocketServer::new(store, settings, launcher, Arc::new(rejoin), owners, || {}))
    }

    #[test]
    fn commands_are_split_like_in_a_shell() {
        assert_eq!(words(r#"Launch "a b" 'c d' e\ f """#), ["Launch", "a b", "c d", "e f", ""]);
        assert_eq!(words(r#"it's fine"#), ["it's", "fine"]);
        assert_eq!(split_cookies("_|WARNING:-a b_|WARNING:-c"), ["_|WARNING:-a b", "_|WARNING:-c"]);
    }

    #[test]
    fn the_password_is_checked() {
        let folder = tempfile::tempdir().unwrap();
        let locked = server(folder.path(), Some("pässwörd"));
        assert_eq!(locked.execute("AUTH pässwörd | Ping"), json!({"ok": true, "result": "Pong"}));
        assert_eq!(locked.execute("Ping")["error"], "Auth format: AUTH <password> | <command>");
        for _ in 0..10 {
            assert_eq!(locked.execute("auth nope | Ping")["error"], "Authentication failed");
        }
        assert_eq!(locked.execute("AUTH pässwörd | Ping")["error"], "Too many failed attempts. Try again later.");
        let other = tempfile::tempdir().unwrap();
        let empty = server(other.path(), Some(""));
        assert!(empty.execute("AUTH x | Ping")["error"].as_str().unwrap().contains("not configured"));
    }

    #[test]
    fn commands_are_answered() {
        let folder = tempfile::tempdir().unwrap();
        let server = server(folder.path(), None);
        let names = json!({"action": "AccountList", "accounts": ["A", "B", "C"], "count": 3});
        assert_eq!(server.execute("accountlist"), json!({"ok": true, "result": names}));
        for (command, text) in [
            ("", "Empty command"),
            ("Add", "Usage: Add <cookie> [cookie2 ...]"),
            ("Launch A", "Usage: Launch <account> <place_id> [private_server] [job_id]"),
            ("Launch X 1", "Account not found: X"),
            ("Launch A x", "place_id must be numeric"),
            ("AutoRejoin start A", "No auto-rejoin config for: A"),
            ("AutoRejoin wait A", "mode must be 'start' or 'stop'"),
            ("Dance", "Unknown command"),
        ] {
            assert_eq!(server.execute(command)["error"], text, "{command}");
        }
    }

    #[test]
    fn other_programs_can_connect_but_pages_cannot() {
        let folder = tempfile::tempdir().unwrap();
        let server = server(folder.path(), None);
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        for (key, value) in
            [("websocket_enabled", json!(true)), ("developer_mode", json!(true)), ("websocket_port", json!(free))]
        {
            server.settings.save(key, value).unwrap();
        }
        server.update();
        let connect = |origin: Option<&str>| {
            use tungstenite::client::IntoClientRequest;
            let mut request = format!("ws://127.0.0.1:{free}").into_client_request().unwrap();
            if let Some(origin) = origin {
                request.headers_mut().insert("Origin", origin.parse().unwrap());
            }
            tungstenite::client(request, TcpStream::connect(("127.0.0.1", free)).unwrap()).map(|(socket, _)| socket)
        };
        let mut socket = connect(None).unwrap();
        socket.send(Message::text("Ping")).unwrap();
        assert_eq!(socket.read().unwrap().to_text().unwrap(), r#"{"ok":true,"result":"Pong"}"#);
        assert!(connect(Some("https://example.com")).is_err());
        server.settings.save("websocket_allowed_origins", json!(["https://example.com"])).unwrap();
        assert!(connect(Some("https://example.com")).is_ok());
        server.stop();
        assert!(matches!(socket.read(), Ok(Message::Close(_)) | Err(_)));
    }
}
