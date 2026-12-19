//! Non-secret UI preferences and Theme Library persisted to `<data_dir>/ui-settings.json`.
//!
//! Never stores cookies, passwords, auth tickets, DEKs, or KEKs.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::platform::BrowserKind;
use crate::state::NavTab;
use crate::theme::{ThemeDefinition, ThemeLibrary};

pub const UI_PREFS_FILENAME: &str = "ui-settings.json";

/// Serializable mirror of [`NavTab`] for sidebar ordering and visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavTabId {
    Accounts,
    MultiRoblox,
    Tiling,
    Settings,
    Console,
}

impl NavTabId {
    pub const DEFAULT_ORDER: [NavTabId; 5] = [
        Self::Accounts,
        Self::MultiRoblox,
        Self::Tiling,
        Self::Settings,
        Self::Console,
    ];

    pub const fn to_tab(self) -> NavTab {
        match self {
            Self::Accounts => NavTab::Accounts,
            Self::MultiRoblox => NavTab::MultiRoblox,
            Self::Tiling => NavTab::Tiling,
            Self::Settings => NavTab::Settings,
            Self::Console => NavTab::Console,
        }
    }

    pub const fn from_tab(tab: NavTab) -> Self {
        match tab {
            NavTab::Accounts => Self::Accounts,
            NavTab::MultiRoblox => Self::MultiRoblox,
            NavTab::Tiling => Self::Tiling,
            NavTab::Settings => Self::Settings,
            NavTab::Console => Self::Console,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Accounts => "Accounts",
            Self::MultiRoblox => "Multi Roblox",
            Self::Tiling => "Window Tiling",
            Self::Settings => "Settings",
            Self::Console => "Console",
        }
    }
}

/// Serializable preferred browser choice for isolated login launches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreferredBrowser {
    #[default]
    Default,
    Chrome,
    Firefox,
}

impl PreferredBrowser {
    pub const fn to_kind(self) -> BrowserKind {
        match self {
            Self::Default => BrowserKind::Default,
            Self::Chrome => BrowserKind::Chrome,
            Self::Firefox => BrowserKind::Firefox,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "System Default",
            Self::Chrome => "Isolated Chrome",
            Self::Firefox => "Isolated Firefox",
        }
    }
}

/// Settings sub-navigation tab inside the 2-column Settings view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsSubTab {
    #[default]
    General,
    Roblox,
    Themes,
    Misc,
    About,
}

impl SettingsSubTab {
    pub const ALL: [SettingsSubTab; 5] = [
        Self::General,
        Self::Roblox,
        Self::Themes,
        Self::Misc,
        Self::About,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Roblox => "Roblox",
            Self::Themes => "Themes",
            Self::Misc => "Misc",
            Self::About => "About",
        }
    }
}

/// Non-secret desktop UI preferences persisted across sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPreferences {
    pub theme_library: ThemeLibrary,
    pub nav_order: Vec<NavTabId>,
    pub hidden_tabs: Vec<NavTabId>,
    pub always_on_top: bool,
    pub smooth_animations: bool,
    pub show_loading_screen: bool,
    pub confirm_before_launch: bool,
    pub max_recent_games: usize,
    pub preferred_browser: PreferredBrowser,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            theme_library: ThemeLibrary::default(),
            nav_order: NavTabId::DEFAULT_ORDER.to_vec(),
            hidden_tabs: Vec::new(),
            always_on_top: false,
            smooth_animations: true,
            show_loading_screen: true,
            confirm_before_launch: false,
            max_recent_games: 10,
            preferred_browser: PreferredBrowser::Default,
        }
    }
}

impl UiPreferences {
    /// Ensure every known tab appears once in `nav_order` and at least `Accounts`/`Settings` stay visible.
    pub fn normalize(&mut self) {
        let mut seen = Vec::new();
        for tab in &self.nav_order {
            if !seen.contains(tab) {
                seen.push(*tab);
            }
        }
        for tab in NavTabId::DEFAULT_ORDER {
            if !seen.contains(&tab) {
                seen.push(tab);
            }
        }
        self.nav_order = seen;
        self.hidden_tabs
            .retain(|t| *t != NavTabId::Accounts && *t != NavTabId::Settings);
        self.max_recent_games = self.max_recent_games.clamp(5, 50);
    }

    pub fn is_tab_hidden(&self, tab: NavTabId) -> bool {
        self.hidden_tabs.contains(&tab)
    }

    pub fn hide_tab(&mut self, tab: NavTabId) {
        if tab == NavTabId::Accounts || tab == NavTabId::Settings {
            return;
        }
        if !self.hidden_tabs.contains(&tab) {
            self.hidden_tabs.push(tab);
        }
    }

    pub fn show_tab(&mut self, tab: NavTabId) {
        self.hidden_tabs.retain(|t| *t != tab);
    }

    pub fn reset_nav(&mut self) {
        self.nav_order = NavTabId::DEFAULT_ORDER.to_vec();
        self.hidden_tabs.clear();
    }

    pub fn active_theme_def(&self) -> ThemeDefinition {
        self.theme_library.active_definition()
    }
}

/// Move element at `from` so it sits before `insert_at` (standard drag-and-drop insertion math).
pub fn move_item_to_slot<T>(items: &mut Vec<T>, from: usize, insert_at: usize) -> bool {
    if from >= items.len() || insert_at > items.len() {
        return false;
    }
    let target = if from < insert_at {
        insert_at - 1
    } else {
        insert_at
    };
    if target == from {
        return false;
    }
    let item = items.remove(from);
    items.insert(target, item);
    true
}

/// Reorder multiple selected indices in `items` as a contiguous block inserted before `insert_at`.
pub fn move_selected_indices<T>(
    items: &mut Vec<T>,
    selected_indices: &[usize],
    insert_at: usize,
) -> bool {
    if selected_indices.is_empty() || insert_at > items.len() {
        return false;
    }
    let mut is_sel = vec![false; items.len()];
    let mut sel_count = 0usize;
    for &idx in selected_indices {
        if idx < items.len() && !is_sel[idx] {
            is_sel[idx] = true;
            sel_count += 1;
        }
    }
    if sel_count == 0 {
        return false;
    }
    let insert_before_kept = (0..insert_at).filter(|&i| !is_sel[i]).count();
    let old: Vec<T> = std::mem::take(items);
    let mut moved = Vec::with_capacity(sel_count);
    let mut kept = Vec::with_capacity(old.len() - sel_count);
    for (i, item) in old.into_iter().enumerate() {
        if is_sel[i] {
            moved.push(item);
        } else {
            kept.push(item);
        }
    }
    let pos = insert_before_kept.min(kept.len());
    items.reserve(kept.len() + moved.len());
    items.extend(kept.drain(..pos));
    items.extend(moved);
    items.extend(kept);
    true
}

pub fn ui_prefs_path(data_dir: &Path) -> PathBuf {
    data_dir.join(UI_PREFS_FILENAME)
}

/// Load non-secret UI preferences from disk, falling back to defaults on missing/corrupt file.
pub fn load_ui_prefs(data_dir: &Path) -> UiPreferences {
    let path = ui_prefs_path(data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return UiPreferences::default();
    };
    let mut prefs: UiPreferences = serde_json::from_slice(&bytes).unwrap_or_default();
    prefs.normalize();
    prefs
}

/// Persist non-secret UI preferences atomically to `<data_dir>/ui-settings.json`.
pub fn save_ui_prefs(data_dir: &Path, prefs: &UiPreferences) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("Failed to create data folder: {e}"))?;
    let json = serde_json::to_string_pretty(prefs)
        .map_err(|e| format!("Failed to serialize UI preferences: {e}"))?;
    let final_path = ui_prefs_path(data_dir);
    let tmp_path = data_dir.join(format!("{UI_PREFS_FILENAME}.tmp"));
    std::fs::write(&tmp_path, json).map_err(|e| format!("Failed to write UI preferences: {e}"))?;
    std::fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("Failed to save UI preferences: {e}"))?;
    Ok(())
}
