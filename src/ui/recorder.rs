//! Listens to the next keys while the user picks one for something.

use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, KeyLocation, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use super::app::App;
use super::window::WindowKey;

/// A key before the interface uses it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyInput {
    /// The letter, or a name like `space`. Always in lower case.
    pub name: String,
    pub pressed: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
}

impl KeyInput {
    /// `None` when the system repeats a key that is held down.
    pub fn new(event: &KeyEvent, modifiers: ModifiersState) -> Option<Self> {
        (!event.repeat).then(|| Self {
            name: name(&event.key_without_modifiers(), event.location),
            pressed: event.state == ElementState::Pressed,
            ctrl: modifiers.control_key(),
            shift: modifiers.shift_key(),
            alt: modifiers.alt_key(),
            win: modifiers.super_key(),
        })
    }
}

fn name(key: &Key, location: KeyLocation) -> String {
    let named = match key {
        Key::Character(text) => {
            return text
                .chars()
                .flat_map(char::to_lowercase)
                .next()
                .map(String::from)
                .unwrap_or_default();
        }
        Key::Named(named) => named,
        _ => return String::new(),
    };
    match named {
        NamedKey::Enter if location == KeyLocation::Numpad => "numpadenter",
        NamedKey::Enter => "enter",
        NamedKey::Space => "space",
        NamedKey::Tab => "tab",
        NamedKey::Backspace => "backspace",
        NamedKey::Delete => "delete",
        NamedKey::Insert => "insert",
        NamedKey::Home => "home",
        NamedKey::End => "end",
        NamedKey::PageUp => "pgup",
        NamedKey::PageDown => "pgdown",
        NamedKey::ArrowUp => "up",
        NamedKey::ArrowDown => "down",
        NamedKey::ArrowLeft => "left",
        NamedKey::ArrowRight => "right",
        NamedKey::Shift => "shift",
        NamedKey::Control => "ctrl",
        NamedKey::Alt => "alt",
        NamedKey::AltGraph => "altgr",
        NamedKey::Super | NamedKey::Meta => "win",
        NamedKey::CapsLock => "capslock",
        NamedKey::NumLock => "numlock",
        NamedKey::ScrollLock => "scrolllock",
        NamedKey::Escape => "esc",
        NamedKey::Pause => "pause",
        other => {
            // Function keys are called F1 to F35.
            let name = format!("{other:?}").to_lowercase();
            let number = name
                .strip_prefix('f')
                .and_then(|number| number.parse::<u8>().ok());
            return if number.is_some() {
                name
            } else {
                String::new()
            };
        }
    }
    .into()
}

/// Gets every key until it returns `false`.
type Listener = Box<dyn FnMut(&mut App, &KeyInput) -> bool>;

/// Takes the keys away from the interface while the user picks one.
#[derive(Default)]
pub struct Recorder(Option<(&'static str, WindowKey, Listener)>);

impl Recorder {
    /// `purpose` tells recordings apart. A new one ends the last one.
    pub fn start(
        &mut self,
        purpose: &'static str,
        window: WindowKey,
        listener: impl FnMut(&mut App, &KeyInput) -> bool + 'static,
    ) {
        self.0 = Some((purpose, window, Box::new(listener)));
    }

    pub fn is_on(&self, purpose: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|(current, ..)| *current == purpose)
    }

    pub fn stop(&mut self, purpose: &str) {
        self.0.take_if(|(current, ..)| *current == purpose);
    }

    pub fn window_left(&mut self, window: WindowKey) {
        self.0.take_if(|(_, current, _)| *current == window);
    }
}

impl App {
    /// Returns whether the key was taken.
    pub fn record(&mut self, window: WindowKey, input: &KeyInput) -> bool {
        let recording = self
            .core
            .recorder
            .0
            .take_if(|(_, current, _)| *current == window);
        let Some((purpose, window, mut listener)) = recording else {
            return false;
        };
        if listener(self, input) && self.core.recorder.0.is_none() {
            self.core.recorder.0 = Some((purpose, window, listener));
        }
        self.run_actions();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_names_of_the_settings() {
        let name = |key| name(&key, KeyLocation::Standard);
        assert_eq!(name(Key::Character("Ş".into())), "ş");
        assert_eq!(name(Key::Character("İ".into())), "i");
        assert_eq!(name(Key::Character("-".into())), "-");
        assert_eq!(name(Key::Named(NamedKey::F12)), "f12");
        assert_eq!(name(Key::Named(NamedKey::PageUp)), "pgup");
        assert_eq!(name(Key::Named(NamedKey::Find)), "");
        assert_eq!(
            super::name(&Key::Named(NamedKey::Enter), KeyLocation::Numpad),
            "numpadenter"
        );
    }
}
