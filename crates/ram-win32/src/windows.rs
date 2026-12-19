//! Visible Roblox window enumeration, monitor work-area resolution, and window tiling.

use ram_core::{Rect, TileLayout};

use crate::error::PlatformError;

/// Metadata for a discovered visible Roblox client window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    /// Raw `HWND` value stored as an integer for cross-platform portability.
    pub hwnd: isize,
    /// Owning process identifier reported by `GetWindowThreadProcessId`.
    pub pid: u32,
    /// Window class name from `GetClassNameW`.
    pub class_name: String,
    /// Window title text from `GetWindowTextW`.
    pub title: String,
    /// Whether the window is currently minimized (`IsIconic`).
    pub is_minimized: bool,
}

/// Physical monitor dimensions with taskbar-adjusted work area (`rcWork`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Usable desktop area excluding taskbar/appbars (`rcWork`).
    pub work_area: Rect,
    /// Full physical monitor rectangle (`rcMonitor`).
    pub monitor_area: Rect,
    /// Whether this is the primary display.
    pub is_primary: bool,
}

/// Summary of a completed window tiling operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileReport {
    /// Monitor area used for layout computation.
    pub monitor: MonitorInfo,
    /// Number of Roblox windows repositioned.
    pub tiled_count: usize,
    /// Exact `(hwnd, rect)` pairs applied in enumeration order.
    pub applied_rects: Vec<(isize, Rect)>,
}

/// Return `true` if the window class and title correspond to a Roblox client window.
pub fn is_roblox_window(class_name: &str, title: &str) -> bool {
    class_name == "WINDOWSCLIENT"
        || (class_name.eq_ignore_ascii_case("ApplicationFrameWindow")
            && title.trim().eq_ignore_ascii_case("Roblox"))
}

/// Enumerate all visible top-level Roblox client windows.
pub fn enumerate_roblox_windows() -> Result<Vec<WindowInfo>, PlatformError> {
    #[cfg(windows)]
    {
        win::enumerate_roblox_windows()
    }
    #[cfg(not(windows))]
    {
        crate::stub::enumerate_roblox_windows()
    }
}

/// Look up monitor geometry (including `rcWork`) for the display containing `(x, y)`.
pub fn monitor_info_at_point(x: i32, y: i32) -> Result<MonitorInfo, PlatformError> {
    #[cfg(windows)]
    {
        win::monitor_info_at_point(x, y)
    }
    #[cfg(not(windows))]
    {
        crate::stub::monitor_info_at_point(x, y)
    }
}

/// Look up monitor geometry for the primary display (origin `(0, 0)`).
pub fn primary_monitor_info() -> Result<MonitorInfo, PlatformError> {
    monitor_info_at_point(0, 0)
}

/// Restore (if minimized) and move/resize a window without altering z-order or focus.
pub fn apply_window_rect(hwnd: isize, rect: Rect) -> Result<(), PlatformError> {
    if !rect.is_valid() {
        return Err(PlatformError::SetWindowPosFailed { hwnd, code: None });
    }
    #[cfg(windows)]
    {
        win::apply_window_rect(hwnd, rect)
    }
    #[cfg(not(windows))]
    {
        crate::stub::apply_window_rect(hwnd, rect)
    }
}

/// Tile all visible Roblox windows inside `monitor.work_area` using `ram_core::compute_tile_rects`.
pub fn tile_roblox_windows(
    monitor: MonitorInfo,
    layout: TileLayout,
    gap: i32,
) -> Result<TileReport, PlatformError> {
    #[cfg(windows)]
    {
        win::tile_roblox_windows(monitor, layout, gap)
    }
    #[cfg(not(windows))]
    {
        crate::stub::tile_roblox_windows(monitor, layout, gap)
    }
}

/// Resolve the monitor at `point` and tile all visible Roblox windows into its work area.
pub fn tile_roblox_windows_on_monitor(
    point: (i32, i32),
    layout: TileLayout,
    gap: i32,
) -> Result<TileReport, PlatformError> {
    let monitor = monitor_info_at_point(point.0, point.1)?;
    tile_roblox_windows(monitor, layout, gap)
}

/// Tile all visible Roblox windows onto the primary monitor's work area.
pub fn tile_roblox_windows_primary(
    layout: TileLayout,
    gap: i32,
) -> Result<TileReport, PlatformError> {
    let monitor = primary_monitor_info()?;
    tile_roblox_windows(monitor, layout, gap)
}

#[cfg(windows)]
mod win {
    use std::mem::size_of;
    use std::ptr;

    use ram_core::{Rect, TileLayout, compute_tile_rects};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow,
    };
    use windows_sys::core::BOOL;

    use crate::error::{PlatformError, last_os_error_code};
    use crate::windows::{MonitorInfo, TileReport, WindowInfo, is_roblox_window};

    const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

    fn rect_from_win32(r: RECT) -> Rect {
        Rect::new(
            r.left,
            r.top,
            r.right.saturating_sub(r.left),
            r.bottom.saturating_sub(r.top),
        )
    }

    fn read_window_class(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` is a writable stack buffer of length 256 UTF-16 code units.
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn read_window_title(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` is a writable stack buffer of length 256 UTF-16 code units.
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is passed directly from `enumerate_roblox_windows` as a live mutable
        // pointer to `Vec<WindowInfo>` on the calling stack.
        let results = unsafe { &mut *(lparam as *mut Vec<WindowInfo>) };

        // SAFETY: `hwnd` is supplied by `EnumWindows` during enumeration.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }

        let class_name = read_window_class(hwnd);
        let title = read_window_title(hwnd);
        if !is_roblox_window(&class_name, &title) {
            return 1;
        }

        let mut pid: u32 = 0;
        // SAFETY: `hwnd` is valid for this callback and `pid` is a live writable `u32`.
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        // SAFETY: `hwnd` is valid for this callback.
        let is_minimized = unsafe { IsIconic(hwnd) } != 0;

        results.push(WindowInfo {
            hwnd: hwnd as isize,
            pid,
            class_name,
            title,
            is_minimized,
        });
        1
    }

    pub(crate) fn enumerate_roblox_windows() -> Result<Vec<WindowInfo>, PlatformError> {
        let mut windows: Vec<WindowInfo> = Vec::new();
        let lparam = (&mut windows as *mut Vec<WindowInfo>) as LPARAM;
        // SAFETY: `enum_windows_proc` only accesses `windows` via `lparam` synchronously during
        // `EnumWindows` and never unwinds (always returns 1).
        let ok = unsafe { EnumWindows(Some(enum_windows_proc), lparam) };
        if ok == 0 {
            return Err(PlatformError::WindowEnumFailed {
                code: last_os_error_code(),
            });
        }
        Ok(windows)
    }

    pub(crate) fn monitor_info_at_point(x: i32, y: i32) -> Result<MonitorInfo, PlatformError> {
        // SAFETY: `MonitorFromPoint` is a pure query with `MONITOR_DEFAULTTOPRIMARY` fallback.
        let hmonitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY) };
        if hmonitor.is_null() {
            return Err(PlatformError::MonitorLookupFailed);
        }

        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcWork: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dwFlags: 0,
        };
        // SAFETY: `hmonitor` is non-null from `MonitorFromPoint` and `info.cbSize` is initialized
        // to `size_of::<MONITORINFO>()` as required by Win32.
        let ok = unsafe { GetMonitorInfoW(hmonitor, &mut info) };
        if ok == 0 {
            return Err(PlatformError::MonitorLookupFailed);
        }

        Ok(MonitorInfo {
            work_area: rect_from_win32(info.rcWork),
            monitor_area: rect_from_win32(info.rcMonitor),
            is_primary: (info.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0,
        })
    }

    pub(crate) fn apply_window_rect(hwnd: isize, rect: Rect) -> Result<(), PlatformError> {
        let raw_hwnd = hwnd as HWND;
        // SAFETY: `raw_hwnd` comes from `enumerate_roblox_windows`. Restoring before positioning
        // ensures minimized clients move into their tiled rectangle reliably.
        unsafe {
            if IsIconic(raw_hwnd) != 0 {
                ShowWindow(raw_hwnd, SW_RESTORE);
            }
        }
        // SAFETY: `SetWindowPos` is called without `HWND_TOPMOST` (`hWndInsertAfter = null`) and
        // preserves z-order and activation state.
        let ok = unsafe {
            SetWindowPos(
                raw_hwnd,
                ptr::null_mut(),
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if ok == 0 {
            return Err(PlatformError::SetWindowPosFailed {
                hwnd,
                code: last_os_error_code(),
            });
        }
        Ok(())
    }

    pub(crate) fn tile_roblox_windows(
        monitor: MonitorInfo,
        layout: TileLayout,
        gap: i32,
    ) -> Result<TileReport, PlatformError> {
        let windows = enumerate_roblox_windows()?;
        // Always compute layout from `monitor.work_area` (`rcWork`) so taskbar space is respected.
        let rects = compute_tile_rects(monitor.work_area, windows.len(), layout, gap);
        let mut applied_rects = Vec::with_capacity(rects.len());

        for (window, rect) in windows.iter().zip(rects.iter().copied()) {
            apply_window_rect(window.hwnd, rect)?;
            applied_rects.push((window.hwnd, rect));
        }

        Ok(TileReport {
            monitor,
            tiled_count: applied_rects.len(),
            applied_rects,
        })
    }
}
