//! The pages of the main window.

pub mod accounts;
pub mod anti_afk;
pub mod auto_rejoin;
pub mod clients;
pub mod console;
pub(super) mod form;
pub mod headless;
pub(super) mod modern;
pub mod multi_roblox;
pub mod settings;
pub mod setup;

use egui::{Align2, Rect, Ui};

use super::app::Core;
use super::fonts::Font;
use super::icons::Icon;
use super::style::style;
use super::text;
use super::widgets::clipped;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Accounts,
    AutoRejoin,
    AntiAfk,
    MultiRoblox,
    Headless,
    Clients,
    Settings,
    Console,
    /// Shown instead of all others until the interface and the encryption were chosen.
    Setup,
}

impl Page {
    pub fn name(self) -> &'static str {
        match self {
            Self::Accounts => "Accounts",
            Self::AutoRejoin => "Auto-Rejoin",
            Self::AntiAfk => "Anti AFK",
            Self::MultiRoblox => "Multi Roblox",
            Self::Headless => "Headless Manager",
            Self::Clients => "Clients",
            Self::Settings => "Settings",
            Self::Console => "Console",
            Self::Setup => "Setup",
        }
    }

    pub fn from_name(name: &str) -> Self {
        let pages = [
            Self::AutoRejoin,
            Self::AntiAfk,
            Self::MultiRoblox,
            Self::Headless,
            Self::Clients,
            Self::Settings,
            Self::Console,
            Self::Setup,
        ];
        pages.into_iter().find(|page| page.name() == name).unwrap_or(Self::Accounts)
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Accounts => Icon::Accounts,
            Self::AutoRejoin => Icon::Refresh,
            Self::AntiAfk => Icon::Clock,
            Self::MultiRoblox => Icon::Windows,
            Self::Headless => Icon::EyeOff,
            Self::Clients => Icon::Game,
            Self::Settings => Icon::Sliders,
            Self::Console => Icon::Terminal,
            Self::Setup => Icon::Shield,
        }
    }
}

/// The name of a page above its contents. The modern interface has it in the frame.
fn heading(ui: &Ui, rect: Rect, name: &str) {
    text::label(ui.painter(), rect, Align2::LEFT_CENTER, name, Font::bold(13.0), style().text);
}

pub struct Pages {
    pub accounts: accounts::AccountsPage,
    pub auto_rejoin: auto_rejoin::AutoRejoinPage,
    pub anti_afk: anti_afk::AntiAfkPage,
    pub multi_roblox: multi_roblox::MultiRobloxPage,
    pub headless: headless::HeadlessPage,
    pub clients: clients::ClientsPage,
    pub settings: settings::SettingsPage,
    pub console: console::ConsolePage,
    pub setup: setup::SetupPage,
}

impl Pages {
    pub fn new(core: &Core) -> Self {
        Self {
            accounts: accounts::AccountsPage::new(core),
            auto_rejoin: auto_rejoin::AutoRejoinPage::default(),
            anti_afk: anti_afk::AntiAfkPage::new(core),
            multi_roblox: multi_roblox::MultiRobloxPage::new(core),
            headless: headless::HeadlessPage::default(),
            clients: clients::ClientsPage::default(),
            settings: settings::SettingsPage::new(core),
            console: console::ConsolePage::new(),
            setup: setup::SetupPage::new(core),
        }
    }

    pub fn show(&mut self, page: Page, core: &mut Core, ui: &mut Ui, rect: Rect) {
        clipped(ui, page, rect, |ui| match page {
            Page::Accounts => self.accounts.show(core, ui, rect),
            Page::AutoRejoin => self.auto_rejoin.show(core, ui, rect),
            Page::AntiAfk => self.anti_afk.show(core, ui, rect),
            Page::MultiRoblox => self.multi_roblox.show(core, ui, rect),
            Page::Headless => self.headless.show(core, ui, rect),
            Page::Clients => self.clients.show(core, ui, rect),
            Page::Settings => self.settings.show(core, ui, rect),
            Page::Console => self.console.show(core, ui, rect),
            Page::Setup => self.setup.show(core, ui, rect),
        });
    }
}
