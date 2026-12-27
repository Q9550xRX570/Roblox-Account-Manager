//! The pages of the main window.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Accounts,
    AutoRejoin,
    AntiAfk,
    MultiRoblox,
    Headless,
    Settings,
    Console,
}
