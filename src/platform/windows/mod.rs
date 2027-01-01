//! Windows. Every unsafe call of the program is in this folder.
#![cfg_attr(test, allow(dead_code))]

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::ui::glyphs::Smoothing;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::Foundation::ERROR_NO_ASSOCIATION;
use windows::Win32::UI::Shell::{
    SE_ERR_ASSOCINCOMPLETE, SE_ERR_NOASSOC, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FE_FONTSMOOTHINGCLEARTYPE, FE_FONTSMOOTHINGORIENTATIONBGR, GetForegroundWindow, MB_ICONERROR, MB_OK,
    MB_SETFOREGROUND, MB_TASKMODAL, MessageBoxW, SPI_GETCLIENTAREAANIMATION, SPI_GETFONTSMOOTHING,
    SPI_GETFONTSMOOTHINGORIENTATION, SPI_GETFONTSMOOTHINGTYPE, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

mod color_pick;
mod counters;
mod files;
mod instance;
mod keys;
pub mod machine;
mod ping;
mod processes;
mod screen;
mod security;
mod tray;
mod video;

pub use color_pick::ColorPick;
pub use counters::GraphicsMeter;
pub use files::{choose_file, create_shortcut, desktop};
pub use instance::Instance;
pub use keys::{GlobalShortcut, is_shortcut, key_of};
pub use ping::ping;
pub use processes::{command_line, description, file_users, kill_process, processes, trim_memory};
pub use screen::{
    conceal_window, cursor, focus_window, foreground_window, frame_of, hide_window, maximize_window, place_window,
    placement_of, resize_window, restore_size, round_corners, send_input, set_title, show_window, stack_window,
    title_of, window_exists, windows_of, work_area,
};
pub use security::{FileLock, NamedMutex, TrustedProgram, is_admin, protect, restart_as_admin, signer_of, unprotect};
pub use tray::Tray;
pub use video::Videos;

/// Hides the console window of a program that has one.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn version() -> (u32, u32, u32) {
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `info` is valid and tells its size.
    let _ = unsafe { windows::Wdk::System::SystemServices::RtlGetVersion(&mut info) };
    (info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)
}

/// For example `Windows-11-10.0.22631`.
pub fn system_name() -> String {
    let (major, minor, build) = version();
    let name = if major == 10 && build >= 22000 { 11 } else { major };
    format!("Windows-{name}-{major}.{minor}.{build}")
}

/// An error window that works before and after the interface does.
pub fn native_error(title: &str, message: &str) {
    let style = MB_OK | MB_ICONERROR | MB_TASKMODAL | MB_SETFOREGROUND;
    // SAFETY: both texts live until the window is closed.
    unsafe { MessageBoxW(None, &HSTRING::from(message), &HSTRING::from(title), style) };
}

/// Starts it without a console window.
pub fn hide_console(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Starts a program without waiting for it.
pub fn start_program(program: &Path, arguments: &[&str]) -> io::Result<()> {
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

/// Opens a link, a file or a folder with the program that is registered for it.
pub fn open_link(link: &str) -> io::Result<()> {
    let link = HSTRING::from(link);
    // SAFETY: the text lives until the call returns.
    let result = unsafe { ShellExecuteW(None, w!("open"), &link, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // Values up to 32 are errors.
    let code = result.0 as isize;
    if code > 32 { Ok(()) } else { Err(shell_error(code as i32)) }
}

/// The shell has own numbers for links nobody opens, everything else knows the one of Windows.
fn shell_error(code: i32) -> io::Error {
    let is_unknown = matches!(code.cast_unsigned(), SE_ERR_ASSOCINCOMPLETE | SE_ERR_NOASSOC);
    io::Error::from_raw_os_error(if is_unknown { ERROR_NO_ASSOCIATION.0 as i32 } else { code })
}

/// Puts a text on the clipboard that is not kept in its history and not sent to other computers.
pub fn copy_secret(text: String) -> Result<(), String> {
    use arboard::SetExtWindows;
    let result = arboard::Clipboard::new().and_then(|mut clipboard| {
        clipboard.set().exclude_from_monitoring().exclude_from_cloud().exclude_from_history().text(text)
    });
    result.map_err(|error| error.to_string())
}

/// The window the user works with.
pub fn active_window() -> isize {
    // SAFETY: has no requirements.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// The name Windows uses to put the windows of this program together on the taskbar.
pub fn set_program_id(id: &str) {
    // SAFETY: the text lives until the call returns.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(id)) };
}

/// Whether the user wants animations in windows.
pub fn shows_animations() -> bool {
    let mut on = BOOL(1);
    // SAFETY: Windows writes one BOOL.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    result.is_err() || on.as_bool()
}

/// How the user wants text to look.
pub fn text_smoothing() -> Smoothing {
    let ask = |what: SYSTEM_PARAMETERS_INFO_ACTION| {
        let mut answer = 0_u32;
        let place = Some((&raw mut answer).cast());
        // SAFETY: every answer fits into `answer`.
        let known = unsafe { SystemParametersInfoW(what, 0, place, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
        known.ok().map(|()| answer)
    };
    let is_on = ask(SPI_GETFONTSMOOTHING).is_none_or(|on| on != 0);
    if !is_on || ask(SPI_GETFONTSMOOTHINGTYPE).is_some_and(|kind| kind != FE_FONTSMOOTHINGCLEARTYPE) {
        Smoothing::Gray
    } else if ask(SPI_GETFONTSMOOTHINGORIENTATION) == Some(FE_FONTSMOOTHINGORIENTATIONBGR) {
        Smoothing::Bgr
    } else {
        Smoothing::Rgb
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_without_a_program_has_the_number_of_windows() {
        assert_eq!(shell_error(31).raw_os_error(), Some(1155));
        assert_eq!(shell_error(5).raw_os_error(), Some(5));
    }
}
