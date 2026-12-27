//! Arranges the windows of Roblox next to each other on the screen with the mouse.

use super::clients;
use crate::core::{Failure, Outcome, Settings};
use crate::platform::keys::{GlobalShortcut, Shortcut};
use crate::platform::screen::{self, Handle, ScreenArea, main_window};
use crate::say;

/// The setting that turns the keys on.
pub const ENABLED: &str = "window_grid_enabled";
/// The setting with the keys.
pub const KEYS: &str = "window_grid_keybind";
pub const DEFAULT_KEYS: &str = "Ctrl+Shift+A";
/// The code of the failure for keys that cannot be used.
pub const INVALID_KEYS: &str = "WINDOW_GRID_KEYBIND_INVALID";
/// Room around every window.
const GAP: i32 = 4;

/// The keys of the settings that arrange the windows.
pub fn keys(settings: &Settings) -> String {
    let keys = settings.text(KEYS);
    if keys.is_empty() {
        DEFAULT_KEYS.into()
    } else {
        keys
    }
}

/// Lets a key combination work in every program until the result is dropped.
pub fn register(keys: &str) -> Outcome<GlobalShortcut> {
    let shortcut = Shortcut::from_text(keys).ok_or_else(|| {
        let shown = if keys.is_empty() { "(empty)" } else { keys };
        let message = format!(
            "Choose one keyboard shortcut using a letter, number, function key, or navigation key. \
             The keybind was reset to {DEFAULT_KEYS}."
        );
        Failure::new(INVALID_KEYS, "Invalid Window Grid Keybind", message)
            .detail(format!("Keybind: {shown}"))
    })?;
    GlobalShortcut::register(shortcut).map_err(|error| {
        const IN_USE: i32 = 1409;
        if error.raw_os_error() == Some(IN_USE) {
            return Failure::new(
                "WINDOW_GRID_KEYBIND_IN_USE",
                "Window Grid Keybind Already In Use",
                "Another application is already using this keybind. Choose a different one.",
            )
            .detail(format!("Keybind: {keys}"));
        }
        Failure::new(
            "WINDOW_GRID_KEYBIND_FAILED",
            "Window Grid Keybind Could Not Be Enabled",
            "Windows could not register the selected keybind.",
        )
        .detail(format!("Keybind: {keys}\nWindows error: {error}"))
    })
}

/// Arranges the visible windows of all running clients.
pub fn arrange() -> Outcome {
    let pids: Vec<u32> = clients::running()
        .iter()
        .map(|client| client.identity.pid)
        .collect();
    let all = screen::windows_of(&pids);
    let windows: Vec<Handle> = pids
        .iter()
        .filter_map(|pid| main_window(&all, *pid, false))
        .map(|window| window.handle)
        .collect();
    if windows.is_empty() {
        return Err(Failure::new(
            "ROBLOX_WINDOWS_NOT_FOUND",
            "No Roblox Windows Found",
            "Open at least one visible Roblox window before using Window Grid.",
        ));
    }
    let room = screen::work_area().ok_or_else(|| {
        Failure::new(
            "WINDOW_GRID_FAILED",
            "Window Grid Failed",
            "The Roblox windows could not be arranged.",
        )
        .detail("Windows did not tell the size of the screen.")
    })?;
    let (count, columns, rows) = tile(&windows, room)?;
    say!("[Window Grid] Arranged {count} Roblox window(s) into a {columns}x{rows} grid.");
    Ok(())
}

/// Returns how many windows were moved, the columns and the rows.
fn tile(windows: &[Handle], room: ScreenArea) -> Outcome<(usize, i32, i32)> {
    let (width, height) = (room.right - room.left, room.bottom - room.top);
    let count = windows.len() as i32;
    let mut columns = (1..)
        .find(|columns| columns * columns >= count)
        .unwrap_or(1);
    let rows_of = |columns: i32| (count + columns - 1) / columns;

    let mut open = Vec::new();
    for (index, window) in windows.iter().enumerate() {
        screen::restore_size(*window);
        match screen::frame_of(*window) {
            Some(frame) => open.push((index as i32, *window, frame)),
            None => say!("[Window Grid] Window {window} cannot be moved."),
        }
    }

    // Roblox does not get smaller than a certain size. Fewer columns give more room.
    let sizes = loop {
        let row = (height / rows_of(columns) - GAP * 2).max(1);
        let mut fits = true;
        let mut sizes = Vec::new();
        for (index, window, [frame_width, frame_height]) in &open {
            let column = index % columns;
            let cell = (column + 1) * width / columns - column * width / columns;
            let wanted = (cell - GAP * 2).max(1);
            // Shorter than its cell when the picture would not be 16:9.
            let wide = ((wanted - frame_width).max(1) * 9 + 8) / 16 + frame_height;
            let high = if count <= 2 {
                row
            } else {
                row.min(wide.max(1))
            };
            match screen::resize_window(*window, wanted, high) {
                Some([width, height]) => {
                    fits &= width <= wanted;
                    sizes.push((*index, *window, height));
                }
                None => say!("[Window Grid] Window {window} cannot be resized."),
            }
        }
        if fits || sizes.is_empty() {
            break sizes;
        }
        if columns == 1 {
            return Err(Failure::new(
                "WINDOW_GRID_MONITOR_TOO_NARROW",
                "Monitor Too Narrow",
                "This monitor cannot fit a Roblox window at its minimum width.",
            ));
        }
        columns -= 1;
    };

    // The rows only overlap when the windows are too high for them. Lower ones are in front.
    let rows = rows_of(columns);
    let highest = sizes.iter().map(|(.., height)| *height).max().unwrap_or(0);
    let span = (height - highest - GAP * 2).max(0);
    let mut front = None;
    let mut moved = 0;
    for (index, window, _) in sizes.iter().rev() {
        let x = room.left + GAP + (index % columns) * width / columns;
        let y = room.top + GAP + (index / columns) * span / (rows - 1).max(1);
        if screen::stack_window(*window, front, x, y) {
            screen::round_corners(*window);
            front = Some(*window);
            moved += 1;
        } else {
            say!("[Window Grid] Window {window} cannot be moved.");
        }
    }
    if moved == 0 {
        return Err(Failure::new(
            "ROBLOX_WINDOWS_MOVE_FAILED",
            "Roblox Windows Could Not Be Arranged",
            "Windows prevented the Roblox windows from being moved.",
        ));
    }
    Ok((moved, columns, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::fake::World;

    /// Arranges `count` windows. Returns the result and left, top, right and bottom of each.
    fn arranged(
        count: u32,
        room: [i32; 4],
        smallest: [i32; 2],
    ) -> (Outcome<(usize, i32, i32)>, Vec<[i32; 4]>) {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let windows: Vec<Handle> = (1..=count).map(|pid| world.window(pid, "Roblox")).collect();
        windows
            .iter()
            .for_each(|window| world.smallest(*window, smallest));
        let [left, top, right, bottom] = room;
        let result = tile(
            &windows,
            ScreenArea {
                left,
                top,
                right,
                bottom,
            },
        );
        let edges = |window: &Handle| {
            let [left, top, width, height] = world.area(*window);
            [left, top, left + width, top + height]
        };
        (result, windows.iter().map(edges).collect())
    }

    fn overlap(areas: &[[i32; 4]]) -> bool {
        let pairs = areas
            .iter()
            .enumerate()
            .flat_map(|(index, a)| areas[index + 1..].iter().map(move |b| (a, b)));
        pairs
            .into_iter()
            .any(|(a, b)| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3])
    }

    const WIDE: [i32; 4] = [0, 0, 3440, 1392];

    #[test]
    fn windows_fill_the_screen_in_rows() {
        // The numbers are the ones of the original.
        let (result, areas) = arranged(9, WIDE, [0, 0]);
        assert_eq!(result.unwrap(), (9, 3, 3));
        assert_eq!([0, 3, 6].map(|index| areas[index][1]), [4, 468, 932]);
        assert_eq!([0, 1, 2].map(|index| areas[index][0]), [4, 1150, 2297]);
        assert_eq!([0, 1, 2].map(|index| areas[index][2]), [1142, 2289, 3436]);
        assert!(!overlap(&areas));

        let (result, areas) = arranged(2, [-3440, 32, 0, 1424], [0, 0]);
        assert_eq!(result.unwrap(), (2, 2, 1));
        assert_eq!(areas, [[-3436, 36, -1724, 1420], [-1716, 36, -4, 1420]]);

        let (result, areas) = arranged(4, WIDE, [0, 0]);
        assert_eq!(result.unwrap(), (4, 2, 2));
        assert_eq!(
            areas,
            [
                [4, 4, 1716, 692],
                [1724, 4, 3436, 692],
                [4, 700, 1716, 1388],
                [1724, 700, 3436, 1388]
            ]
        );
        assert_eq!(
            arranged(1, [-1280, 0, 0, 984], [0, 0]).1,
            [[-1276, 4, -4, 980]]
        );
    }

    #[test]
    fn big_windows_get_fewer_columns_and_overlap_downwards() {
        let (result, areas) = arranged(9, [0, 0, 1920, 1040], [800, 0]);
        assert_eq!(result.unwrap(), (9, 2, 5));
        assert_eq!(areas[8][3], 1036);
        assert!(!overlap(&areas));

        let (result, areas) = arranged(4, WIDE, [0, 800]);
        assert_eq!(result.unwrap(), (4, 2, 2));
        assert!(areas[0][3] > areas[2][1] && areas[0][2] <= areas[1][0]);
        assert_eq!(areas[3][3], 1388);

        let (result, areas) = arranged(2, [0, 0, 1280, 984], [800, 0]);
        assert_eq!(result.unwrap(), (2, 1, 2));
        assert_eq!(areas, [[4, 4, 1276, 488], [4, 496, 1276, 980]]);
        let (result, _) = arranged(3, [0, 0, 700, 1040], [800, 0]);
        assert_eq!(result.unwrap_err().code, "WINDOW_GRID_MONITOR_TOO_NARROW");
    }

    #[test]
    fn only_visible_windows_of_clients_are_arranged() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        assert_eq!(arrange().unwrap_err().code, "ROBLOX_WINDOWS_NOT_FOUND");
        world.start(7, 10.0, "");
        let hidden = world.window(7, "Roblox");
        screen::conceal_window(hidden);
        assert_eq!(arrange().unwrap_err().code, "ROBLOX_WINDOWS_NOT_FOUND");
        world.start(5, 20.0, "");
        let window = world.window(5, "Roblox");
        screen::maximize_window(window);
        arrange().unwrap();
        assert!(!world.is_maximized(window));
        assert_eq!(world.area(window), [4, 4, 1912, 1032]);
        assert_eq!(world.area(hidden), [10, 20, 800, 600]);
    }

    #[test]
    fn keys_are_checked() {
        let folder = tempfile::tempdir().unwrap();
        let world = World::new(folder.path());
        let settings = Settings::new(folder.path());
        assert_eq!(keys(&settings), "Ctrl+Shift+A");
        settings.save(KEYS, "Alt+F2").unwrap();
        assert_eq!(keys(&settings), "Alt+F2");
        let code = |keys| register(keys).err().map(|failure| failure.code);
        assert_eq!(code("Ctrl+Plus").as_deref(), Some(INVALID_KEYS));
        let taken = register("Alt+F2").unwrap();
        assert_eq!(world.shortcuts(), [Shortcut::from_text("Alt+F2").unwrap()]);
        assert_eq!(
            code("Alt+F2").as_deref(),
            Some("WINDOW_GRID_KEYBIND_IN_USE")
        );
        drop(taken);
        assert_eq!(code("Alt+F2"), None);
        assert!(world.shortcuts().is_empty());
    }
}
