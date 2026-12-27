//! Windows of other programs, the mouse and the keyboard.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput, SetActiveWindow, SetFocus, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GW_OWNER, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetWindow, GetWindowPlacement, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    HWND_TOP, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SC_MINIMIZE, SC_RESTORE,
    SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SW_HIDE, SW_MAXIMIZE, SW_RESTORE, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SetForegroundWindow,
    SetWindowPlacement, SetWindowPos, ShowWindow, ShowWindowAsync, WINDOWPLACEMENT,
    WINDOWPLACEMENT_FLAGS, WM_SETTEXT, WM_SYSCOMMAND,
};
use windows::core::{BOOL, HSTRING};

use super::keys::key_of;
use crate::platform::keys::{MouseButton, Press};
use crate::platform::screen::{Handle, ScreenArea, Window, WindowPlacement};

fn hwnd(handle: Handle) -> HWND {
    HWND(handle.0 as *mut _)
}

fn handle(hwnd: HWND) -> Handle {
    Handle(hwnd.0 as isize)
}

/// Every window of some programs, also hidden ones.
pub fn windows_of(pids: &[u32]) -> Vec<Window> {
    struct Search<'a> {
        pids: &'a [u32],
        found: Vec<(HWND, u32)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
        // SAFETY: the pointer comes from the call below, which waits until the end.
        let search = unsafe { &mut *(search.0 as *mut Search<'_>) };
        let mut pid = 0;
        // SAFETY: the number lives until the call returns.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if search.pids.contains(&pid) {
            search.found.push((hwnd, pid));
        }
        true.into()
    }
    if pids.is_empty() {
        return Vec::new();
    }
    let mut search = Search {
        pids,
        found: Vec::new(),
    };
    // SAFETY: `search` outlives the call, and only `visit` uses it meanwhile.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    let describe = |(hwnd, pid): (HWND, u32)| {
        let area = area_of(hwnd)?;
        // SAFETY: a window that is gone is an error.
        let (visible, owner) =
            unsafe { (IsWindowVisible(hwnd).as_bool(), GetWindow(hwnd, GW_OWNER)) };
        Some(Window {
            handle: handle(hwnd),
            pid,
            title: title_of(handle(hwnd)),
            visible,
            owned: owner.is_ok_and(|owner| !owner.is_invalid()),
            width: area.right - area.left,
            height: area.bottom - area.top,
        })
    };
    search.found.into_iter().filter_map(describe).collect()
}

fn area_of(hwnd: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    // SAFETY: the area lives until the call returns.
    unsafe { GetWindowRect(hwnd, &mut area) }
        .ok()
        .map(|()| area)
}

pub fn title_of(handle: Handle) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer knows its length. Windows answers for windows of other programs
    // by itself, so this never waits for them.
    let length = unsafe { GetWindowTextW(hwnd(handle), &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub fn window_exists(handle: Handle) -> bool {
    // SAFETY: works with every value.
    unsafe { IsWindow(Some(hwnd(handle))) }.as_bool()
}

fn command(handle: Handle, command: u32) {
    // SAFETY: the message has no pointers.
    let _ = unsafe {
        PostMessageW(
            Some(hwnd(handle)),
            WM_SYSCOMMAND,
            WPARAM(command as usize),
            LPARAM(0),
        )
    };
}

/// Hides a window and lets its program rest as if it was minimized. Does not wait.
pub fn hide_window(handle: Handle) {
    conceal_window(handle);
    command(handle, SC_MINIMIZE);
}

/// Shows a window that was hidden by [`hide_window`]. Does not wait.
pub fn show_window(handle: Handle) {
    command(handle, SC_RESTORE);
    // SAFETY: a window that is gone is an error.
    let _ = unsafe { ShowWindowAsync(hwnd(handle), SW_SHOW) };
}

/// Only makes a window invisible.
pub fn conceal_window(handle: Handle) {
    // SAFETY: a window that is gone is an error.
    let _ = unsafe { ShowWindowAsync(hwnd(handle), SW_HIDE) };
}

pub fn maximize_window(handle: Handle) {
    // SAFETY: a window that is gone is an error.
    unsafe {
        let _ = ShowWindowAsync(hwnd(handle), SW_SHOW);
        let _ = ShowWindowAsync(hwnd(handle), SW_MAXIMIZE);
    }
}

pub fn placement_of(handle: Handle) -> Option<WindowPlacement> {
    let mut found = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: `found` is valid and tells its size.
    unsafe { GetWindowPlacement(hwnd(handle), &mut found) }.ok()?;
    let area = found.rcNormalPosition;
    Some(WindowPlacement {
        flags: found.flags.0,
        show: found.showCmd,
        minimized: [found.ptMinPosition.x, found.ptMinPosition.y],
        maximized: [found.ptMaxPosition.x, found.ptMaxPosition.y],
        normal: [area.left, area.top, area.right, area.bottom],
    })
}

pub fn place_window(handle: Handle, placement: &WindowPlacement) {
    let point = |[x, y]: [i32; 2]| POINT { x, y };
    let [left, top, right, bottom] = placement.normal;
    let placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        flags: WINDOWPLACEMENT_FLAGS(placement.flags),
        showCmd: placement.show,
        ptMinPosition: point(placement.minimized),
        ptMaxPosition: point(placement.maximized),
        rcNormalPosition: RECT {
            left,
            top,
            right,
            bottom,
        },
    };
    // SAFETY: the placement is valid and tells its size.
    let _ = unsafe { SetWindowPlacement(hwnd(handle), &placement) };
}

/// The window the user works with.
pub fn foreground_window() -> Option<Handle> {
    // SAFETY: has no requirements.
    let found = unsafe { GetForegroundWindow() };
    (!found.is_invalid()).then(|| handle(found))
}

/// Tries to bring a window to the front. Windows only allows that to the program the user
/// works with, so this one joins the input of the windows in question for a moment.
pub fn focus_window(target: Handle) -> bool {
    if foreground_window() == Some(target) {
        return true;
    }
    let window = hwnd(target);
    // SAFETY: windows can disappear at any time, then these calls are errors. Every
    // thread that was joined is separated again.
    unsafe {
        let own = GetCurrentThreadId();
        let mut joined = Vec::new();
        for other in [
            GetWindowThreadProcessId(window, None),
            GetWindowThreadProcessId(GetForegroundWindow(), None),
        ] {
            if other != 0
                && other != own
                && !joined.contains(&other)
                && AttachThreadInput(own, other, true).as_bool()
            {
                joined.push(other);
            }
        }
        let _ = BringWindowToTop(window);
        let _ = SetForegroundWindow(window);
        let _ = SetActiveWindow(window);
        let _ = SetFocus(Some(window));
        for other in joined {
            let _ = AttachThreadInput(own, other, false);
        }
    }
    foreground_window() == Some(target)
}

/// Changes the title. A program that does not answer is not waited for.
pub fn set_title(handle: Handle, title: &str) -> bool {
    let title = HSTRING::from(title);
    let mut accepted = 0usize;
    let how = SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT;
    // SAFETY: both values live until the call returns.
    let delivered = unsafe {
        let text = LPARAM(title.as_ptr() as isize);
        SendMessageTimeoutW(
            hwnd(handle),
            WM_SETTEXT,
            WPARAM(0),
            text,
            how,
            250,
            Some(&mut accepted),
        )
    };
    delivered.0 != 0 && accepted != 0
}

fn send(input: INPUT) -> bool {
    // SAFETY: the input is valid and the size is right.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
}

/// Presses or releases something. The wheel only turns when it is pressed.
pub fn send_input(press: Press, down: bool) -> bool {
    let mouse = |flags, data: i32| {
        let input = MOUSEINPUT {
            mouseData: data as u32,
            dwFlags: flags,
            ..Default::default()
        };
        send(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: input },
        })
    };
    match press {
        Press::Mouse(button) => {
            let (pressed, released, data) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                MouseButton::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
                MouseButton::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
            };
            mouse(if down { pressed } else { released }, data)
        }
        Press::Wheel { up } => !down || mouse(MOUSEEVENTF_WHEEL, if up { 120 } else { -120 }),
        Press::Key { code, extended } => key(code, extended, down),
        Press::Letter(letter) => key_of(letter).is_some_and(|code| key(code, false, down)),
    }
}

fn key(code: u16, extended: bool, down: bool) -> bool {
    // Games look at the place of a key on the keyboard, not at its code.
    // SAFETY: has no requirements.
    let place = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYBD_EVENT_FLAGS(0);
    for (wanted, flag) in [
        (!down, KEYEVENTF_KEYUP),
        (extended, KEYEVENTF_EXTENDEDKEY),
        (place != 0, KEYEVENTF_SCANCODE),
    ] {
        if wanted {
            flags |= flag;
        }
    }
    let code = VIRTUAL_KEY(if place == 0 { code } else { 0 });
    let input = KEYBDINPUT {
        wVk: code,
        wScan: place,
        dwFlags: flags,
        ..Default::default()
    };
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: input },
    })
}

/// The position of the mouse in pixels.
pub fn cursor() -> [i32; 2] {
    let mut point = POINT::default();
    // SAFETY: the point lives until the call returns.
    let _ = unsafe { GetCursorPos(&mut point) };
    [point.x, point.y]
}

/// The screen with the mouse, without the taskbar.
pub fn work_area() -> Option<ScreenArea> {
    let [x, y] = cursor();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is valid and tells its size.
    let found = unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcWork;
    found.as_bool().then_some(ScreenArea {
        left,
        top,
        right,
        bottom,
    })
}

/// Undoes maximizing and minimizing.
pub fn restore_size(handle: Handle) {
    // SAFETY: a window that is gone is an error.
    unsafe {
        for _ in 0..2 {
            if IsIconic(hwnd(handle)).as_bool() || IsZoomed(hwnd(handle)).as_bool() {
                let _ = ShowWindow(hwnd(handle), SW_RESTORE);
            }
        }
    }
}

/// How much wider and higher a window is than what is inside of its border.
pub fn frame_of(handle: Handle) -> Option<[i32; 2]> {
    let outer = area_of(hwnd(handle))?;
    let mut inner = RECT::default();
    // SAFETY: the area lives until the call returns.
    unsafe { GetClientRect(hwnd(handle), &mut inner) }.ok()?;
    Some([
        outer.right - outer.left - inner.right,
        outer.bottom - outer.top - inner.bottom,
    ])
}

/// Changes the size. Returns the size the window took, programs can have a smallest one.
pub fn resize_window(handle: Handle, width: i32, height: i32) -> Option<[i32; 2]> {
    let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: a window that is gone is an error.
    unsafe { SetWindowPos(hwnd(handle), None, 0, 0, width, height, how) }.ok()?;
    let area = area_of(hwnd(handle))?;
    Some([area.right - area.left, area.bottom - area.top])
}

/// Moves a window and puts it behind another one, or in front of all.
pub fn stack_window(handle: Handle, behind: Option<Handle>, x: i32, y: i32) -> bool {
    let behind = behind.map_or(HWND_TOP, hwnd);
    // SAFETY: a window that is gone is an error.
    unsafe {
        SetWindowPos(
            hwnd(handle),
            Some(behind),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .is_ok()
}

/// Windows 11 draws small windows without round corners unless it is told to.
pub fn round_corners(handle: Handle) {
    let round = DWMWCP_ROUND;
    let size = size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32;
    // SAFETY: the value lives until the call returns and has the size.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd(handle),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size,
        )
    };
}
