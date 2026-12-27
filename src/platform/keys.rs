//! Names of keys, as they are saved in the settings, and what Windows calls them.

#[cfg(test)]
pub use super::fake::{GlobalShortcut, key_of};
pub use super::system::is_shortcut;
#[cfg(not(test))]
pub use super::system::{GlobalShortcut, key_of};

/// Something the program can press for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Key {
        code: u16,
        extended: bool,
    },
    /// Its key depends on the keyboard layout.
    Letter(char),
    Mouse(MouseButton),
    /// Turns the wheel, up or down.
    Wheel {
        up: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

fn function_key(name: &str, last: u16) -> Option<u16> {
    let number: u16 = name.strip_prefix(['f', 'F'])?.parse().ok()?;
    (1..=last).contains(&number).then(|| 0x70 + number - 1)
}

impl Press {
    /// Understands the names the program saves, like `w`, `space`, `f5` or `lmb`.
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        let key = |code: u16| {
            Some(Self::Key {
                code,
                extended: false,
            })
        };
        // These have a second key with the same code on the number block.
        let extended = |code: u16| {
            Some(Self::Key {
                code,
                extended: true,
            })
        };
        match name.as_str() {
            "lmb" => Some(Self::Mouse(MouseButton::Left)),
            "rmb" => Some(Self::Mouse(MouseButton::Right)),
            "mmb" => Some(Self::Mouse(MouseButton::Middle)),
            "mback" => Some(Self::Mouse(MouseButton::Back)),
            "mfwd" => Some(Self::Mouse(MouseButton::Forward)),
            "scroll_up" => Some(Self::Wheel { up: true }),
            "scroll_down" => Some(Self::Wheel { up: false }),
            "backspace" => key(0x08),
            "tab" => key(0x09),
            "enter" => key(0x0D),
            "numpadenter" => extended(0x0D),
            "shift" => key(0x10),
            "ctrl" => key(0x11),
            "alt" => key(0x12),
            "altgr" => extended(0x12),
            "capslock" => key(0x14),
            "space" => key(0x20),
            "pgup" => extended(0x21),
            "pgdown" => extended(0x22),
            "end" => extended(0x23),
            "home" => extended(0x24),
            "left" => extended(0x25),
            "up" => extended(0x26),
            "right" => extended(0x27),
            "down" => extended(0x28),
            "insert" => extended(0x2D),
            "delete" => extended(0x2E),
            "win" => extended(0x5B),
            "numlock" => key(0x90),
            "scrolllock" => key(0x91),
            _ => {
                let mut letters = name.chars();
                match (letters.next(), letters.next()) {
                    (Some(letter), None) => Some(Self::Letter(letter)),
                    _ => key(function_key(&name, 12)?),
                }
            }
        }
    }
}

/// A key combination that works in every program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub win: bool,
    pub code: u16,
}

impl Shortcut {
    /// The name of a key in a shortcut. `None` when the program does not know it.
    pub fn name_of(key: &str) -> Option<String> {
        let mut letters = key.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            // The key is named after what is printed on it, a Turkish i is not an I.
            return Some(
                match key_of(letter).and_then(|code| u8::try_from(code).ok()) {
                    Some(code) if code.is_ascii_alphanumeric() => char::from(code).into(),
                    _ if letter == 'i' => "\u{130}".into(),
                    _ => letter.to_uppercase().collect(),
                },
            );
        }
        let name = match key {
            "space" => "Space",
            "enter" => "Return",
            "numpadenter" => "Enter",
            "tab" => "Tab",
            "backspace" => "Backspace",
            "delete" => "Del",
            "insert" => "Ins",
            "home" => "Home",
            "end" => "End",
            "pgup" => "PgUp",
            "pgdown" => "PgDown",
            "up" => "Up",
            "down" => "Down",
            "left" => "Left",
            "right" => "Right",
            "capslock" => "CapsLock",
            "pause" => "Pause",
            _ => return function_key(key, 24).map(|_| key.to_uppercase()),
        };
        Some(name.into())
    }

    /// Reads a text like `Ctrl+Shift+A`.
    pub fn from_text(text: &str) -> Option<Self> {
        if text.contains(',') {
            return None;
        }
        let mut shortcut = Self {
            alt: false,
            ctrl: false,
            shift: false,
            win: false,
            code: 0,
        };
        for part in text
            .split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            match part.to_uppercase().replace(' ', "").as_str() {
                "CTRL" | "CONTROL" => shortcut.ctrl = true,
                "SHIFT" => shortcut.shift = true,
                "ALT" => shortcut.alt = true,
                "META" | "WIN" | "WINDOWS" => shortcut.win = true,
                _ if shortcut.code != 0 => return None,
                name => shortcut.code = Self::code(name)?,
            }
        }
        (shortcut.code != 0).then_some(shortcut)
    }

    fn code(name: &str) -> Option<u16> {
        let mut letters = name.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            if letter.is_ascii_alphanumeric() {
                return Some(letter as u16);
            }
            // Other letters are on different keys in every language.
            let letter = letter
                .to_lowercase()
                .next()
                .filter(|letter| letter.is_alphabetic())?;
            return key_of(letter);
        }
        function_key(name, 24).or_else(|| {
            Some(match name {
                "BACKSPACE" => 0x08,
                "TAB" => 0x09,
                "ENTER" | "RETURN" => 0x0D,
                "PAUSE" => 0x13,
                "CAPSLOCK" => 0x14,
                "ESC" | "ESCAPE" => 0x1B,
                "SPACE" => 0x20,
                "PGUP" | "PAGEUP" => 0x21,
                "PGDOWN" | "PAGEDOWN" => 0x22,
                "END" => 0x23,
                "HOME" => 0x24,
                "LEFT" => 0x25,
                "UP" => 0x26,
                "RIGHT" => 0x27,
                "DOWN" => 0x28,
                "INS" | "INSERT" => 0x2D,
                "DEL" | "DELETE" => 0x2E,
                _ => return None,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_names_are_understood() {
        let key = |code, extended| Some(Press::Key { code, extended });
        assert_eq!(Press::from_name("w"), Some(Press::Letter('w')));
        assert_eq!(Press::from_name("W"), Some(Press::Letter('w')));
        assert_eq!(Press::from_name("ş"), Some(Press::Letter('ş')));
        assert_eq!(Press::from_name("SPACE"), key(0x20, false));
        assert_eq!(Press::from_name("up"), key(0x26, true));
        assert_eq!(Press::from_name("f12"), key(0x7B, false));
        assert_eq!(
            Press::from_name("lmb"),
            Some(Press::Mouse(MouseButton::Left))
        );
        assert_eq!(
            Press::from_name("scroll_down"),
            Some(Press::Wheel { up: false })
        );
        for unknown in ["", "f13", "f0", "numpad5"] {
            assert_eq!(Press::from_name(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn shortcuts_are_read_like_the_original() {
        let read = |text| Shortcut::from_text(text);
        let expected = Shortcut {
            alt: false,
            ctrl: true,
            shift: true,
            win: false,
            code: 0x41,
        };
        assert_eq!(read("Ctrl+Shift+A"), Some(expected));
        assert_eq!(read(" control + SHIFT + a "), Some(expected));
        assert_eq!(read("F5").unwrap().code, 0x74);
        assert_eq!(read("Alt+F24").unwrap().code, 0x87);
        assert_eq!(
            read("Meta+Page Up").unwrap(),
            Shortcut {
                win: true,
                ctrl: false,
                shift: false,
                code: 0x21,
                ..expected
            }
        );
        for wrong in [
            "",
            "Ctrl+Shift",
            "Ctrl+A, Ctrl+B",
            "A+B",
            "F25",
            "Ctrl+Plus",
            "Ctrl+.",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn keys_of_a_turkish_keyboard_work() {
        let name = |key| Shortcut::name_of(key).unwrap();
        assert_eq!(
            ["a", "5", "ı", "i", "ş", "f5", "pgup"].map(name),
            ["A", "5", "I", "İ", "Ş", "F5", "PgUp"]
        );
        assert_eq!(Shortcut::name_of("scrolllock"), None);
        let code = |text| Shortcut::from_text(text).map(|shortcut| shortcut.code);
        assert_eq!(code("Ctrl+I"), Some(0x49));
        assert_eq!(code("Ctrl+İ"), Some(0xDE));
        assert_eq!(code("Ctrl+Ş"), Some(0xBA));
        assert_eq!(code("Ctrl+Я"), None);
    }
}
