//! Key combinations that work in every program.

use std::ffi::c_void;
use std::io;
use std::marker::PhantomData;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VkKeyScanW,
};
use windows::Win32::UI::WindowsAndMessaging::{MSG, WM_HOTKEY};

use crate::platform::keys::Shortcut;

const ID: i32 = 0x5241;

/// The key that types a letter with the current keyboard.
pub fn key_of(letter: char) -> Option<u16> {
    let mut units = [0u16; 2];
    let [unit] = letter.encode_utf16(&mut units) else {
        return None;
    };
    // SAFETY: has no requirements.
    let found = unsafe { VkKeyScanW(*unit) };
    (found != -1).then_some(found as u16 & 0xFF)
}

/// Lets the thread that created it know when the keys are pressed, see [`is_shortcut`].
/// There can be only one at a time.
pub struct GlobalShortcut(PhantomData<*const ()>);

impl GlobalShortcut {
    pub fn register(shortcut: Shortcut) -> io::Result<Self> {
        let mut modifiers = MOD_NOREPEAT;
        let held: [(bool, HOT_KEY_MODIFIERS); 4] = [
            (shortcut.alt, MOD_ALT),
            (shortcut.ctrl, MOD_CONTROL),
            (shortcut.shift, MOD_SHIFT),
            (shortcut.win, MOD_WIN),
        ];
        for (_, modifier) in held.into_iter().filter(|(needed, _)| *needed) {
            modifiers |= modifier;
        }
        // SAFETY: has no requirements.
        unsafe { RegisterHotKey(None, ID, modifiers, u32::from(shortcut.code)) }
            .map_err(|error| io::Error::from_raw_os_error(error.code().0 & 0xFFFF))?;
        Ok(Self(PhantomData))
    }
}

impl Drop for GlobalShortcut {
    fn drop(&mut self) {
        // SAFETY: has no requirements, this is the thread that registered it.
        let _ = unsafe { UnregisterHotKey(None, ID) };
    }
}

/// Whether a message for this thread tells that the keys of a [`GlobalShortcut`] were
/// pressed. `message` comes from the event loop and is valid.
pub fn is_shortcut(message: *const c_void) -> bool {
    // SAFETY: the event loop only hands out pointers to messages.
    let message = unsafe { &*message.cast::<MSG>() };
    message.message == WM_HOTKEY && message.wParam.0 == ID as usize
}
