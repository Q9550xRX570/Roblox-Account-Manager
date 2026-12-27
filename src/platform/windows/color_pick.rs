//! Picks a color from the screen. The click is kept from the program below the mouse.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CLR_INVALID, GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN,
    WM_LBUTTONUP,
};

static CLICKED: AtomicBool = AtomicBool::new(false);

/// Lives until the user has picked a color or changed their mind.
pub struct ColorPick(HHOOK);

unsafe extern "system" fn watch(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && matches!(message.0 as u32, WM_LBUTTONDOWN | WM_LBUTTONUP) {
        if message.0 as u32 == WM_LBUTTONUP {
            CLICKED.store(true, Ordering::Relaxed);
        }
        return LRESULT(1);
    }
    // SAFETY: passes on what Windows gave to this function.
    unsafe { CallNextHookEx(None, code, message, data) }
}

impl ColorPick {
    pub fn is_possible() -> bool {
        true
    }

    pub fn start() -> Option<Self> {
        CLICKED.store(false, Ordering::Relaxed);
        // SAFETY: the function stays loaded, and dropping the result removes the hook.
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            SetWindowsHookExW(WH_MOUSE_LL, Some(watch), Some(module.into()), 0)
                .ok()
                .map(Self)
        }
    }

    /// Place of the mouse and the color there.
    pub fn under_mouse(&self) -> Option<([i32; 2], [u8; 3])> {
        let at = super::screen::cursor();
        // SAFETY: the screen is released again.
        let color = unsafe {
            let screen = GetDC(None);
            let color = GetPixel(screen, at[0], at[1]);
            ReleaseDC(None, screen);
            color
        };
        (color.0 != CLR_INVALID).then(|| {
            (
                at,
                [color.0 as u8, (color.0 >> 8) as u8, (color.0 >> 16) as u8],
            )
        })
    }

    pub fn is_done(&self) -> bool {
        CLICKED.load(Ordering::Relaxed)
    }
}

impl Drop for ColorPick {
    fn drop(&mut self) {
        // SAFETY: the hook was set by `start` and is removed once.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}
