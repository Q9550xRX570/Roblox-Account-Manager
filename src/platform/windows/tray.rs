//! The icon next to the clock. It has its own thread and an invisible window for its messages.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetMessageW, GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LR_LOADFROMFILE, LoadImageW,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
    SM_CYSMICON, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
    WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::core::language::shown;
use crate::platform::tray::{TrayError, TrayEvent};

const NEWS: u32 = WM_APP + 1;
/// There is a notification to show.
const NOTIFY: u32 = WM_APP + 2;
const SHOW: usize = 1;
const EXIT: usize = 2;
/// The first preset, the others follow.
const PRESETS: usize = 100;

/// Titles and texts that were not shown yet.
type Waiting = Arc<Mutex<VecDeque<[String; 2]>>>;

struct State {
    waiting: Waiting,
    data: NOTIFYICONDATAW,
    /// Sent when the taskbar starts again and has forgotten every icon.
    taskbar_is_new: u32,
    /// The names in the menu.
    presets: Box<dyn Fn() -> Vec<String>>,
    tell: Box<dyn Fn(TrayEvent)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The icon is there for as long as this lives.
pub struct Tray {
    window: isize,
    waiting: Waiting,
    thread: Option<JoinHandle<()>>,
}

fn tell(event: TrayEvent) {
    STATE.with_borrow(|state| {
        if let Some(state) = state {
            (state.tell)(event);
        }
    });
}

/// Fills a text of Windows, which ends with a zero.
fn fill(place: &mut [u16], text: &str) {
    place.fill(0);
    let last = place.len() - 1;
    for (place, letter) in place[..last].iter_mut().zip(text.encode_utf16()) {
        *place = letter;
    }
}

fn show_notifications() {
    STATE.with_borrow(|state| {
        let Some(state) = state else { return };
        let next = || state.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).pop_front();
        while let Some([title, text]) = next() {
            let mut data = state.data;
            data.uFlags = NIF_INFO;
            data.dwInfoFlags = NIIF_WARNING;
            let (mut words, mut head) = ([0; 256], [0; 64]);
            fill(&mut words, &text);
            fill(&mut head, &title);
            data.szInfo = words;
            data.szInfoTitle = head;
            // SAFETY: the window and the icon exist until the thread ends.
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
        }
    });
}

fn word(text: &str) -> HSTRING {
    HSTRING::from(&*shown(text))
}

fn show_menu(window: HWND) {
    let presets = STATE.with_borrow(|state| state.as_ref().map(|state| (state.presets)()).unwrap_or_default());
    // SAFETY: the menu is destroyed here together with the one inside of it, the texts live until they are copied.
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, SHOW, &word("Show UI"));
        if !presets.is_empty()
            && let Ok(inner) = CreatePopupMenu()
        {
            for (index, name) in presets.iter().enumerate() {
                // One of these marks the letter behind it.
                let name = HSTRING::from(name.replace('&', "&&"));
                let _ = AppendMenuW(inner, MF_STRING, PRESETS + index, &name);
            }
            let _ = AppendMenuW(menu, MF_POPUP, inner.0 as usize, &word("Launch Preset"));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, EXIT, &word("Exit"));
        let [x, y] = super::screen::cursor();
        // Otherwise the menu stays open when the user clicks somewhere else.
        let _ = SetForegroundWindow(window);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, window, None);
        let _ = DestroyMenu(menu);
        picked.0 as usize
    };
    match picked {
        SHOW => tell(TrayEvent::Show),
        EXIT => tell(TrayEvent::Exit),
        PRESETS.. => {
            if let Some(name) = presets.into_iter().nth(picked - PRESETS) {
                tell(TrayEvent::Preset(name));
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn receive(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    match message {
        NEWS => match second.0 as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => tell(TrayEvent::Show),
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(window),
            _ => {}
        },
        NOTIFY => show_notifications(),
        // SAFETY: both belong to this thread.
        WM_CLOSE => unsafe { _ = DestroyWindow(window) },
        WM_DESTROY => unsafe {
            // Without its window Windows does not find the icon any more, and it stays until the mouse touches it.
            if let Some(data) = STATE.with_borrow(|state| state.as_ref().map(|state| state.data)) {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
            PostQuitMessage(0);
        },
        _ => {
            let data = STATE.with_borrow(|state| {
                state.as_ref().filter(|state| message != 0 && state.taskbar_is_new == message).map(|state| state.data)
            });
            if let Some(data) = data {
                // SAFETY: the window and the icon exist until the thread ends.
                let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
            }
            // SAFETY: passes on what Windows gave to this function.
            return unsafe { DefWindowProcW(window, message, first, second) };
        }
    }
    LRESULT(0)
}

fn load_icon(file: Option<PathBuf>) -> Option<HICON> {
    // SAFETY: the name lives until the icon is loaded. 1 is the icon of the program itself.
    unsafe {
        let (width, height) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let from_file = file.and_then(|file| {
            let name = HSTRING::from(file.as_os_str());
            LoadImageW(None, &name, IMAGE_ICON, width, height, LR_LOADFROMFILE).ok()
        });
        let icon = from_file.or_else(|| {
            let module = GetModuleHandleW(None).ok()?;
            let name = PCWSTR(1 as *const u16);
            LoadImageW(Some(module.into()), name, IMAGE_ICON, width, height, LR_DEFAULTCOLOR).ok()
        });
        icon.map(|icon| HICON(icon.0))
    }
}

fn run(
    title: &str,
    file: Option<PathBuf>,
    presets: Box<dyn Fn() -> Vec<String>>,
    event: Box<dyn Fn(TrayEvent)>,
    waiting: Waiting,
    ready: &Sender<Result<isize, TrayError>>,
) {
    let failed = |error: windows::core::Error| TrayError::Failed(error.to_string());
    let Some(icon) = load_icon(file) else {
        let _ = ready.send(Err(TrayError::NoIcon));
        return;
    };
    // SAFETY: the window, its messages and the icon are only used on this thread.
    unsafe {
        let class = w!("RobloxAccountManagerTray");
        let window = GetModuleHandleW(None).and_then(|module| {
            // Fails when the class exists from an earlier icon, which is fine.
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(receive),
                hInstance: module.into(),
                lpszClassName: class,
                ..Default::default()
            });
            let style = WINDOW_EX_STYLE(0);
            CreateWindowExW(style, class, class, WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(module.into()), None)
        });
        let window = match window {
            Ok(window) => window,
            Err(error) => {
                let _ = DestroyIcon(icon);
                let _ = ready.send(Err(failed(error)));
                return;
            }
        };
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: NEWS,
            hIcon: icon,
            ..Default::default()
        };
        let mut tip = [0; 128];
        fill(&mut tip, title);
        data.szTip = tip;
        let taskbar_is_new = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.set(Some(State { waiting, data, taskbar_is_new, presets, tell: event }));
        if Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
            let _ = ready.send(Ok(window.0 as isize));
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        } else {
            let _ = ready.send(Err(TrayError::Unavailable));
            let _ = DestroyWindow(window);
        }
        STATE.set(None);
        let _ = DestroyIcon(icon);
    }
}

impl Tray {
    /// Shows the icon from `file` or, without one, the icon of the program.
    pub fn new(
        title: &'static str,
        file: Option<PathBuf>,
        presets: impl Fn() -> Vec<String> + Send + 'static,
        event: impl Fn(TrayEvent) + Send + 'static,
    ) -> Result<Self, TrayError> {
        let (ready, answer) = channel();
        let waiting = Waiting::default();
        let own = waiting.clone();
        let thread = thread::Builder::new()
            .name("tray".into())
            .spawn(move || run(title, file, Box::new(presets), Box::new(event), own, &ready))
            .map_err(|error| TrayError::Failed(error.to_string()))?;
        let window = answer.recv().unwrap_or(Err(TrayError::Unavailable))?;
        Ok(Self { window, waiting, thread: Some(thread) })
    }

    /// Shows a notification. A click on it is the same as one on the icon.
    pub fn notify(&self, title: &str, text: &str) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        waiting.push_back([title.to_owned(), text.to_owned()]);
        drop(waiting);
        // SAFETY: sending a message to a window that is already gone only fails.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), NOTIFY, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: sending a message to a window that is already gone only fails.
        let sent = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take()
            && sent.is_ok()
        {
            let _ = thread.join();
        }
    }
}
