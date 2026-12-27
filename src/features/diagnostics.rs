//! Console output, session logs and crash reports.

use std::collections::VecDeque;
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::Local;
use regex_lite::Regex;

use crate::core::{APP_VERSION, paths};
use crate::theme::Rgb;

pub const DEFAULT_LOG_RETENTION: i64 = 20;
const RECENT_LINES: usize = 500;
const CONSOLE_LINES: usize = 2000;

/// One line for the Console page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    pub text: String,
    pub color: Option<Rgb>,
}

type Wakeup = Box<dyn Fn() + Send>;

#[derive(Default)]
struct State {
    recent: VecDeque<String>,
    console: VecDeque<ConsoleLine>,
    wakeup: Option<Wakeup>,
    log: Option<BufWriter<File>>,
    log_path: Option<PathBuf>,
    stage: String,
    heartbeat: Option<Instant>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        stage: "process start".into(),
        ..State::default()
    })
});
static STOPPED: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, State> {
    STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

static REDACTIONS: LazyLock<[(Regex, &str); 7]> = LazyLock::new(|| {
    [
        (
            r#"(?i)roblox-player:[^\s"'<>]+"#,
            "[REDACTED ROBLOX LAUNCH URL]",
        ),
        (r#"(?i)(\.ROBLOSECURITY\s*=\s*)[^;\s"']+"#, "${1}[REDACTED]"),
        (
            r#"(?i)(["']?(?:cookie|password|auth_ticket)["']?\s*[:=]\s*["'])[^"']+"#,
            "${1}[REDACTED]",
        ),
        (r#"(?i)(privateServerLinkCode=)[^&\s"']+"#, "${1}[REDACTED]"),
        (r"(?i)(link code:\s*)[A-Za-z0-9_-]+", "${1}[REDACTED]"),
        (
            r#"https://(?:canary\.)?discord(?:app)?\.com/api/webhooks/[^\s"']+"#,
            "[REDACTED DISCORD WEBHOOK]",
        ),
        (
            r#"_\|WARNING:-DO-NOT-SHARE-THIS\.[^\s"']+"#,
            "[REDACTED ROBLOX COOKIE]",
        ),
    ]
    .map(|(pattern, replacement)| (Regex::new(pattern).expect("valid pattern"), replacement))
});

/// Removes cookies, passwords and launch links from text that is shown or stored.
pub fn redact(text: &str) -> String {
    let mut text = text.to_owned();
    for (pattern, replacement) in REDACTIONS.iter() {
        if let std::borrow::Cow::Owned(cleaned) = pattern.replace_all(&text, *replacement) {
            text = cleaned;
        }
    }
    text
}

fn timestamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

fn color_of(line: &str) -> Option<Rgb> {
    [
        ("[ERROR]", Rgb(0xEF, 0x53, 0x50)),
        ("[SUCCESS]", Rgb(0x66, 0xBB, 0x6A)),
        ("[WARNING]", Rgb(0xFF, 0xA7, 0x26)),
        ("[INFO]", Rgb(0x5B, 0xB8, 0xFF)),
        ("[Auto-Rejoin]", Rgb(0xAB, 0x47, 0xBC)),
    ]
    .into_iter()
    .find(|(marker, _)| line.contains(marker))
    .map(|(_, color)| color)
}

fn record(line: &str, source: &str) {
    if line.trim().is_empty() {
        return;
    }
    let cleaned = redact(line.trim_end_matches(['\r', '\n']));
    let time = timestamp();
    let entry = format!("[{time}] [{source}] {cleaned}");
    let mut state = state();
    if state.recent.len() == RECENT_LINES {
        state.recent.pop_front();
    }
    if let Some(log) = &mut state.log {
        let _ = writeln!(log, "{entry}");
    }
    state.recent.push_back(entry);
    if state.console.len() == CONSOLE_LINES {
        state.console.pop_front();
    }
    let first = state.console.is_empty();
    state.console.push_back(ConsoleLine {
        text: format!("[{time}] {cleaned}"),
        color: color_of(&cleaned),
    });
    if first && let Some(wakeup) = &state.wakeup {
        wakeup();
    }
}

/// Used by [`say!`](crate::say).
pub fn print(text: impl Display) {
    let text = text.to_string();
    // There is no console window in the release build.
    let _ = writeln!(std::io::stdout(), "{}", redact(&text));
    for line in text.split('\n') {
        record(line, "stdout");
    }
}

pub fn record_message(message: impl Display, level: &str) {
    record(&format!("[{level}] {message}"), "diagnostics");
}

/// Called when the first line arrives after [`take_console_lines`].
pub fn set_console_wakeup(wakeup: impl Fn() + Send + 'static) {
    state().wakeup = Some(Box::new(wakeup));
}

pub fn take_console_lines() -> Vec<ConsoleLine> {
    state().console.drain(..).collect()
}

pub fn flush_session_log() {
    if let Some(log) = &mut state().log {
        let _ = log.flush();
    }
}

pub fn session_log_path() -> Option<PathBuf> {
    state().log_path.clone()
}

pub fn recent_lines(limit: usize) -> Vec<String> {
    let state = state();
    let skip = state.recent.len().saturating_sub(limit.max(1));
    state.recent.iter().skip(skip).cloned().collect()
}

pub fn set_startup_stage(stage: &str) {
    state().stage = stage.to_owned();
    record_message(format!("Startup stage: {stage}"), "INFO");
}

/// Tells the health check that the interface answers.
pub fn pulse() {
    state().heartbeat = Some(Instant::now());
}

fn root() -> PathBuf {
    let preferred = paths::data_dir();
    if fs::create_dir_all(&preferred).is_ok() {
        return preferred;
    }
    let fallback = std::env::temp_dir().join("EvanovarRAM");
    let _ = fs::create_dir_all(&fallback);
    fallback
}

/// Deletes the oldest log files. Returns how many were deleted.
pub fn prune_old_logs(root: &Path, keep: i64, protect: Option<&Path>) -> usize {
    let Some(keep) = usize::try_from(keep).ok().filter(|keep| *keep > 0) else {
        return 0;
    };
    let mut removed = 0;
    for (folder, prefix) in [
        ("logs", "session-"),
        ("logs", "hang-"),
        ("logs", "update-"),
        ("crash_logs", "crash-"),
    ] {
        let Ok(entries) = fs::read_dir(root.join(folder)) else {
            continue;
        };
        let mut files: Vec<_> = entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with(prefix) && name.ends_with(".log")
            })
            .filter_map(|entry| {
                let data = entry.metadata().ok()?;
                data.is_file()
                    .then_some((data.modified().ok()?, entry.path()))
            })
            .collect();
        files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
        for (_, path) in files.into_iter().skip(keep) {
            if protect == Some(path.as_path()) {
                continue;
            }
            removed += usize::from(fs::remove_file(path).is_ok());
        }
    }
    removed
}

fn report_header(context: &str, fatal: bool) -> String {
    let stage = state().stage.clone();
    format!(
        "Evanovar RAM crash report\nTimestamp: {}\nApplication version: {APP_VERSION}\nMode: {}\n\
         System: {}\nExecutable: {}\nThread: {}\nStartup stage: {stage}\nFatal: {fatal}\nContext: {}\n",
        timestamp(),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        crate::platform::system_name(),
        redact(
            &std::env::current_exe()
                .unwrap_or_default()
                .to_string_lossy()
        ),
        std::thread::current().name().unwrap_or("unnamed"),
        redact(context),
    )
}

/// Saves a crash report. Returns where, if it could be written.
pub fn report_crash(context: &str, error: &str, fatal: bool) -> Option<PathBuf> {
    let folder = root().join("crash_logs");
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S_%6f");
    let path = folder.join(format!("crash-{stamp}.log"));
    let report = format!(
        "{}\nException:\n{}\n\nRecent console:\n{}\n",
        report_header(context, fatal),
        redact(error.trim_end()),
        recent_lines(200).join("\n"),
    );
    let written = fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&path, report))
        .is_ok();
    let first_line = error.lines().next().unwrap_or_default();
    record(&format!("[ERROR] {context}: {first_line}"), "diagnostics");
    flush_session_log();
    written.then_some(path)
}

/// A message box that works without the interface.
pub fn show_native_error(title: &str, message: &str) {
    crate::platform::native_error(&redact(title), &redact(message));
}

fn on_panic(info: &std::panic::PanicHookInfo<'_>) {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("unnamed").to_owned();
    let text = info
        .payload()
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".into());
    let place = info.location().map(ToString::to_string).unwrap_or_default();
    let trace = std::backtrace::Backtrace::force_capture();
    let error = format!("{text}\n  at {place}\n\n{trace}");
    if name == "main" {
        let path = report_crash("Unhandled main-thread exception", &error, true);
        let place = path
            .or_else(session_log_path)
            .unwrap_or_else(|| "AccountManagerData".into());
        show_native_error(
            "Evanovar RAM Crashed",
            &format!(
                "The application encountered an unexpected error.\n\nCrash report:\n{}",
                place.display()
            ),
        );
    } else {
        let path = report_crash(
            &format!("Unhandled background exception in {name}"),
            &error,
            false,
        );
        let place = path
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        record(
            &format!("[ERROR] Background task crashed. Report: {place}"),
            "diagnostics",
        );
    }
}

/// Warnings from the libraries end up in the log as well.
struct Forward;

impl log::Log for Forward {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Error
            || (metadata.level() <= log::Level::Warn && metadata.target().starts_with("ram"))
    }

    fn log(&self, entry: &log::Record<'_>) {
        if self.enabled(entry.metadata()) {
            let level = if entry.level() == log::Level::Error {
                "ERROR"
            } else {
                "WARNING"
            };
            record_message(format_args!("{}: {}", entry.target(), entry.args()), level);
        }
    }

    fn flush(&self) {}
}

/// Starts the session log and catches crashes.
pub fn install(keep_logs: i64) {
    let root = root();
    let folder = root.join("logs");
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let path = folder.join(format!("session-{stamp}.log"));
    let file = fs::create_dir_all(&folder)
        .and_then(|()| File::options().append(true).create(true).open(&path))
        .ok();
    {
        let mut state = state();
        state.log = file.map(|file| BufWriter::with_capacity(8192, file));
        state.log_path = Some(path.clone());
    }
    prune_old_logs(&root, keep_logs, Some(&path));
    std::panic::set_hook(Box::new(on_panic));
    if log::set_logger(&Forward).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    record_message(
        format!("Diagnostics started. Session log: {}", path.display()),
        "INFO",
    );
    set_startup_stage("diagnostics initialized");
}

/// Writes a report when the interface stops answering. `ping` asks it to call [`pulse`].
pub fn watch_interface(ping: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("diagnostics-health".into())
        .spawn(move || {
            let mut warned = false;
            while !STOPPED.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(5));
                ping();
                flush_session_log();
                let Some(stalled) = state().heartbeat.map(|at| at.elapsed()) else {
                    continue;
                };
                if stalled < Duration::from_secs(15) {
                    warned = false;
                } else if stalled >= Duration::from_secs(30) && !warned {
                    warned = true;
                    report_stall(stalled);
                }
            }
        });
}

fn report_stall(stalled: Duration) {
    let seconds = stalled.as_secs_f32();
    let folder = root().join("logs");
    let path = folder.join(format!(
        "hang-{}.log",
        Local::now().format("%Y-%m-%d_%H-%M-%S_%6f")
    ));
    let report = format!(
        "UI heartbeat stalled for {seconds:.1} seconds.\n\n{}\nRecent console:\n{}\n",
        report_header("Interface does not answer", false),
        recent_lines(200).join("\n"),
    );
    if fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&path, report))
        .is_ok()
    {
        record_message(
            format!("UI hang report saved: {}", path.display()),
            "WARNING",
        );
    }
    record_message(
        format!("The UI event loop has not responded for {seconds:.1} seconds."),
        "WARNING",
    );
}

/// Closes the session log so its folder can be deleted. Call [`resume_session_log`]
/// afterwards.
pub fn release_session_log() -> Option<PathBuf> {
    let mut state = state();
    state.log = None;
    state.log_path.take()
}

pub fn resume_session_log(path: Option<PathBuf>) {
    let Some(path) = path.filter(|path| path.is_file()) else {
        return;
    };
    let mut state = state();
    state.log = File::options()
        .append(true)
        .open(&path)
        .ok()
        .map(BufWriter::new);
    state.log_path = Some(path);
}

pub fn shutdown(exit_code: i32) {
    STOPPED.store(true, Ordering::Relaxed);
    record_message(format!("Application exit code: {exit_code}"), "INFO");
    let mut state = state();
    if let Some(mut log) = state.log.take() {
        let _ = log.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_removed() {
        for (text, expected) in [
            (
                "open roblox-player:1+launchmode:play+gameinfo:abc now",
                "open [REDACTED ROBLOX LAUNCH URL] now",
            ),
            (
                ".ROBLOSECURITY = abc123; path=/",
                ".ROBLOSECURITY = [REDACTED]; path=/",
            ),
            (
                r#"{"cookie": "abc", "name": "x"}"#,
                r#"{"cookie": "[REDACTED]", "name": "x"}"#,
            ),
            (r#"Password='p w'"#, "Password='[REDACTED]'"),
            (
                "?privateServerLinkCode=99&x=1",
                "?privateServerLinkCode=[REDACTED]&x=1",
            ),
            ("Link code: abc_D-9.", "Link code: [REDACTED]."),
            (
                "https://discord.com/api/webhooks/1/abc",
                "[REDACTED DISCORD WEBHOOK]",
            ),
            (
                "got _|WARNING:-DO-NOT-SHARE-THIS.--x|_ABC done",
                "got [REDACTED ROBLOX COOKIE] done",
            ),
            ("nothing here", "nothing here"),
        ] {
            assert_eq!(redact(text), expected);
        }
    }

    #[test]
    fn old_logs_are_pruned_per_kind() {
        let folder = tempfile::tempdir().unwrap();
        let logs = folder.path().join("logs");
        fs::create_dir(&logs).unwrap();
        let now = std::time::SystemTime::now();
        for n in 0..5u64 {
            for name in [format!("session-{n}.log"), format!("hang-{n}.log")] {
                let file = File::create(logs.join(name)).unwrap();
                file.set_modified(now - Duration::from_secs(100 - n))
                    .unwrap();
            }
        }
        fs::write(logs.join("notes.txt"), "x").unwrap();
        let protect = logs.join("session-0.log");
        assert_eq!(prune_old_logs(folder.path(), 2, Some(&protect)), 5);
        assert!(
            protect.exists()
                && logs.join("session-4.log").exists()
                && logs.join("notes.txt").exists()
        );
        assert!(!logs.join("session-2.log").exists());
        assert_eq!(
            prune_old_logs(folder.path(), 0, None),
            0,
            "0 keeps everything"
        );
    }

    #[test]
    fn lines_get_their_color() {
        assert_eq!(color_of("[ERROR] x"), Some(Rgb(0xEF, 0x53, 0x50)));
        assert_eq!(color_of("[Auto-Rejoin] x"), Some(Rgb(0xAB, 0x47, 0xBC)));
        assert_eq!(color_of("x"), None);
    }
}
