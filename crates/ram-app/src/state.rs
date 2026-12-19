//! Pure-Rust headless state and view-model logic for `ram-app`.
//!
//! All filtering, sorting, selection, form validation, idle auto-lock tracking, and secret
//! clearing live here with zero `egui` dependency so they are fast to unit-test on Linux.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ram_core::{
    AccountGroup, AccountId, AccountRecord, LaunchTarget, PresenceState, ProtectorMode,
    SecretString, Tag, ThemeId, TileLayout, VaultPayload,
};
use ram_roblox::{AuthenticatedUser, UserPresence, parse_private_server_link};
use zeroize::Zeroize;

/// Recommended minimum length for user-chosen master passwords and backup passphrases.
pub const RECOMMENDED_MIN_PASSWORD_LEN: usize = 8;

/// Row density option matching `ui-palette.md`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowDensity {
    #[default]
    Compact,
    Comfortable,
}

impl RowDensity {
    /// Pixel height for data rows.
    pub const fn row_height(self) -> f32 {
        match self {
            Self::Compact => 28.0,
            Self::Comfortable => 34.0,
        }
    }

    /// Toggle between compact and comfortable density.
    pub const fn toggle(self) -> Self {
        match self {
            Self::Compact => Self::Comfortable,
            Self::Comfortable => Self::Compact,
        }
    }

    /// Display label for UI controls.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Comfortable => "Comfortable",
        }
    }
}

/// Sortable columns in the account table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortColumn {
    #[default]
    Username,
    UserId,
    Status,
    Group,
    Alias,
    LastLaunched,
}

/// Sort order for the account table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

impl SortDirection {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// Group chip filter state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GroupFilter {
    #[default]
    All,
    Ungrouped,
    Group(String),
}

/// Active filter and sort parameters for the account table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountFilter {
    pub search: String,
    pub group: GroupFilter,
    pub tags: BTreeSet<Tag>,
    pub sort_by: SortColumn,
    pub sort_dir: SortDirection,
}

impl AccountFilter {
    /// Update sort state when a column header is clicked.
    pub fn click_column(&mut self, column: SortColumn) {
        if self.sort_by == column {
            self.sort_dir = self.sort_dir.toggle();
        } else {
            self.sort_by = column;
            self.sort_dir = SortDirection::Asc;
        }
    }

    /// Toggle a tag filter chip on or off.
    pub fn toggle_tag(&mut self, tag: Tag) {
        if !self.tags.remove(&tag) {
            self.tags.insert(tag);
        }
    }

    /// Clear search query, group selection, and tag filters while keeping sort order.
    pub fn clear_filters(&mut self) {
        self.search.clear();
        self.group = GroupFilter::All;
        self.tags.clear();
    }

    /// Returns `true` if any filter constraint is active.
    pub fn has_active_filters(&self) -> bool {
        !self.search.trim().is_empty() || self.group != GroupFilter::All || !self.tags.is_empty()
    }

    /// Test whether `account` satisfies all active filter criteria.
    pub fn matches(&self, account: &AccountRecord, group_name: Option<&str>) -> bool {
        match &self.group {
            GroupFilter::All => {}
            GroupFilter::Ungrouped => {
                if account.group_id.is_some() {
                    return false;
                }
            }
            GroupFilter::Group(target_id) => {
                if account.group_id.as_deref() != Some(target_id.as_str()) {
                    return false;
                }
            }
        }

        if !self.tags.is_empty() && !self.tags.iter().all(|req| account.tags.contains(req)) {
            return false;
        }

        let needle = self.search.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }

        account.username.to_ascii_lowercase().contains(&needle)
            || account
                .display_name
                .as_deref()
                .is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
            || account
                .alias
                .as_deref()
                .is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
            || account.notes.to_ascii_lowercase().contains(&needle)
            || account.user_id.to_string().contains(&needle)
            || group_name.is_some_and(|g| g.to_ascii_lowercase().contains(&needle))
            || account
                .tags
                .iter()
                .any(|t| t.as_str().to_ascii_lowercase().contains(&needle))
    }

    /// Return indices into `accounts` matching active filters, ordered by the active sort column.
    pub fn filter_and_sort(
        &self,
        accounts: &[AccountRecord],
        groups: &[AccountGroup],
    ) -> Vec<usize> {
        let group_lookup = |id: Option<&str>| -> Option<&str> {
            let id = id?;
            groups.iter().find(|g| g.id == id).map(|g| g.name.as_str())
        };

        let mut indices: Vec<usize> = accounts
            .iter()
            .enumerate()
            .filter(|(_, acc)| self.matches(acc, group_lookup(acc.group_id.as_deref())))
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&a_idx, &b_idx| {
            let a = &accounts[a_idx];
            let b = &accounts[b_idx];
            let ord = match self.sort_by {
                SortColumn::Username => a
                    .username
                    .to_ascii_lowercase()
                    .cmp(&b.username.to_ascii_lowercase()),
                SortColumn::UserId => a.user_id.cmp(&b.user_id),
                SortColumn::Status => presence_sort_rank(&a.presence)
                    .cmp(&presence_sort_rank(&b.presence))
                    .then_with(|| {
                        a.username
                            .to_ascii_lowercase()
                            .cmp(&b.username.to_ascii_lowercase())
                    }),
                SortColumn::Group => {
                    let ga = group_lookup(a.group_id.as_deref())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let gb = group_lookup(b.group_id.as_deref())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    ga.cmp(&gb).then_with(|| {
                        a.username
                            .to_ascii_lowercase()
                            .cmp(&b.username.to_ascii_lowercase())
                    })
                }
                SortColumn::Alias => {
                    let aa = a.alias.as_deref().unwrap_or("").to_ascii_lowercase();
                    let ab = b.alias.as_deref().unwrap_or("").to_ascii_lowercase();
                    aa.cmp(&ab).then_with(|| {
                        a.username
                            .to_ascii_lowercase()
                            .cmp(&b.username.to_ascii_lowercase())
                    })
                }
                SortColumn::LastLaunched => a
                    .last_launched_unix
                    .unwrap_or(0)
                    .cmp(&b.last_launched_unix.unwrap_or(0)),
            };
            match self.sort_dir {
                SortDirection::Asc => ord,
                SortDirection::Desc => ord.reverse(),
            }
        });

        indices
    }
}

/// Rank order for presence sorting (active sessions first).
pub const fn presence_sort_rank(presence: &PresenceState) -> u8 {
    match presence {
        PresenceState::InGame { .. } => 0,
        PresenceState::InStudio { .. } => 1,
        PresenceState::Online => 2,
        PresenceState::Invisible => 3,
        PresenceState::Unknown => 4,
        PresenceState::Offline => 5,
    }
}

/// Human-readable label for a [`PresenceState`].
pub const fn presence_label(presence: &PresenceState) -> &'static str {
    match presence {
        PresenceState::Online => "Online",
        PresenceState::InGame { .. } => "In Game",
        PresenceState::InStudio { .. } => "In Studio",
        PresenceState::Offline => "Offline",
        PresenceState::Invisible => "Invisible",
        PresenceState::Unknown => "Unknown",
    }
}

/// Primary sidebar navigation tabs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NavTab {
    #[default]
    Accounts,
    MultiRoblox,
    Tiling,
    Settings,
    Console,
}

/// Bounded activity log entry rendered on the Console tab (always redacted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityLogEntry {
    pub timestamp_unix: i64,
    pub kind: NoticeKind,
    pub message: String,
}

/// Maximum number of entries retained in the in-memory Console log.
pub const MAX_ACTIVITY_LOG_ENTRIES: usize = 100;

/// Maximum number of recent places remembered in the Actions panel.
pub const MAX_RECENT_PLACES: usize = 10;

/// Right-hand Actions panel quick-join form state.
#[derive(Default)]
pub struct QuickJoinForm {
    pub place_id_input: String,
    pub private_link_input: String,
    pub error: Option<String>,
    pub submitting: bool,
}

impl fmt::Debug for QuickJoinForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuickJoinForm")
            .field("place_id_input", &self.place_id_input)
            .field(
                "private_link_input",
                &if self.private_link_input.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("error", &self.error)
            .field("submitting", &self.submitting)
            .finish()
    }
}

impl QuickJoinForm {
    /// Zeroize and clear the masked private server link buffer.
    pub fn clear_sensitive(&mut self) {
        self.private_link_input.zeroize();
        self.private_link_input.clear();
    }

    /// Build a validated [`LaunchTarget`] from either the private link field or Place ID field.
    pub fn build_target(&self) -> Result<(LaunchTarget, Option<u64>), String> {
        let link = self.private_link_input.trim();
        if !link.is_empty() {
            let parsed = parse_private_server_link(link)
                .map_err(|_| "Enter a valid official roblox.com private server link.".to_owned())?;
            let place_id = match &parsed {
                LaunchTarget::PrivateServerLink { place_id, .. } => Some(*place_id),
                LaunchTarget::PlaceId { place_id } | LaunchTarget::PlaceJob { place_id, .. } => {
                    Some(*place_id)
                }
            };
            return Ok((parsed, place_id));
        }

        let place_raw = self.place_id_input.trim();
        let place_id = place_raw
            .parse::<u64>()
            .map_err(|_| "Enter a valid numeric Place ID.".to_owned())?;
        if place_id == 0 {
            return Err("Place ID must be greater than zero.".to_owned());
        }
        Ok((LaunchTarget::PlaceId { place_id }, Some(place_id)))
    }
}

/// Human-readable, plain-English label for a [`ProtectorMode`].
pub const fn protector_mode_label(mode: ProtectorMode) -> &'static str {
    match mode {
        ProtectorMode::Dpapi => "Windows Account Lock",
        ProtectorMode::Password => "Custom Password",
    }
}

/// Compact header badge matching the account list status indicator.
pub const fn protector_badge_label(mode: ProtectorMode) -> &'static str {
    match mode {
        ProtectorMode::Dpapi => "[WINDOWS ENCRYPTED]",
        ProtectorMode::Password => "[PASSWORD ENCRYPTED]",
    }
}

/// Plain-language explanation of how a [`ProtectorMode`] protects saved accounts.
pub const fn protector_mode_summary(mode: ProtectorMode) -> &'static str {
    match mode {
        ProtectorMode::Dpapi => {
            "Tied to your Windows sign-in. Opens automatically on this PC — no password to remember."
        }
        ProtectorMode::Password => {
            "Locked with a password you choose. You type it every time you open the app (works anywhere if you copy the vault file)."
        }
    }
}

/// Severity for user-facing status banners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Transient non-secret feedback banner shown in the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusNotice {
    pub kind: NoticeKind,
    pub message: String,
}

impl StatusNotice {
    pub fn info(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Info,
            message: message.into(),
        }
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Success,
            message: message.into(),
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Warning,
            message: message.into(),
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Error,
            message: message.into(),
        }
    }
}

/// High-level vault lifecycle stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultStage {
    Inspecting,
    FirstRun,
    Locked { mode: ProtectorMode },
    Unlocked { mode: ProtectorMode },
}

/// Form backing first-run vault creation and unlock screens.
///
/// Passwords are zeroized on drop and redacted in [`fmt::Debug`].
pub struct UnlockForm {
    pub selected_mode: ProtectorMode,
    pub password: String,
    pub confirm_password: String,
    pub error: Option<String>,
    pub submitting: bool,
}

impl UnlockForm {
    pub fn new(dpapi_available: bool) -> Self {
        Self {
            selected_mode: if dpapi_available {
                ProtectorMode::Dpapi
            } else {
                ProtectorMode::Password
            },
            password: String::new(),
            confirm_password: String::new(),
            error: None,
            submitting: false,
        }
    }

    /// Zeroize and clear all password input buffers immediately.
    pub fn clear_secrets(&mut self) {
        self.password.zeroize();
        self.confirm_password.zeroize();
    }
}

impl Drop for UnlockForm {
    fn drop(&mut self) {
        self.clear_secrets();
    }
}

impl fmt::Debug for UnlockForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockForm")
            .field("selected_mode", &self.selected_mode)
            .field("password", &"[REDACTED]")
            .field("confirm_password", &"[REDACTED]")
            .field("error", &self.error)
            .field("submitting", &self.submitting)
            .finish()
    }
}

/// Single vs. bulk cookie import tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportMode {
    #[default]
    Single,
    Bulk,
}

/// Non-secret summary for a successfully imported account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSuccessSummary {
    pub user_id: u64,
    pub username: String,
    pub updated_existing: bool,
}

/// Per-item import outcome (never retains raw cookie values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportItemOutcome {
    pub index: usize,
    pub result: Result<ImportSuccessSummary, String>,
}

/// Form backing the cookie import modal.
///
/// Raw cookie buffers are zeroized on drop and immediately after submit/cancel.
#[derive(Default)]
pub struct ImportForm {
    pub mode: ImportMode,
    pub single_cookie: String,
    pub single_alias: String,
    pub bulk_cookies: String,
    pub group_id: Option<String>,
    pub tags_input: String,
    pub error: Option<String>,
    pub submitting: bool,
    pub outcomes: Vec<ImportItemOutcome>,
}

impl ImportForm {
    /// Zeroize and clear all cookie input buffers immediately.
    pub fn clear_secrets(&mut self) {
        self.single_cookie.zeroize();
        self.bulk_cookies.zeroize();
    }

    /// Reset form state after closing the modal.
    pub fn reset_and_clear(&mut self) {
        self.clear_secrets();
        self.single_alias.clear();
        self.tags_input.clear();
        self.error = None;
        self.submitting = false;
    }

    /// Count how many non-empty candidate cookie lines are currently entered in bulk mode.
    pub fn bulk_candidate_count(&self) -> usize {
        self.bulk_cookies
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .count()
    }

    /// Extract normalized cookies from the current form tab and wrap them in [`SecretString`].
    pub fn collect_cookies(&self) -> Vec<(usize, SecretString)> {
        match self.mode {
            ImportMode::Single => {
                if let Some(cookie) = normalize_cookie(&self.single_cookie) {
                    vec![(1, cookie)]
                } else {
                    Vec::new()
                }
            }
            ImportMode::Bulk => parse_bulk_cookies(&self.bulk_cookies),
        }
    }
}

impl Drop for ImportForm {
    fn drop(&mut self) {
        self.clear_secrets();
    }
}

impl fmt::Debug for ImportForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportForm")
            .field("mode", &self.mode)
            .field("single_cookie", &"[REDACTED]")
            .field("single_alias", &self.single_alias)
            .field("bulk_cookies", &"[REDACTED]")
            .field("group_id", &self.group_id)
            .field("tags_input", &self.tags_input)
            .field("error", &self.error)
            .field("submitting", &self.submitting)
            .field("outcomes_len", &self.outcomes.len())
            .finish()
    }
}

/// Form backing the Settings modal (password migration and encrypted backup export/import).
pub struct SettingsForm {
    pub new_password: String,
    pub confirm_new_password: String,
    pub backup_export_path: String,
    pub backup_export_password: String,
    pub backup_export_confirm: String,
    pub backup_import_path: String,
    pub backup_import_password: String,
    pub backup_import_replace: bool,
    pub busy: bool,
    pub feedback: Option<StatusNotice>,
}

impl SettingsForm {
    pub fn new(default_export_path: String) -> Self {
        Self {
            new_password: String::new(),
            confirm_new_password: String::new(),
            backup_export_path: default_export_path,
            backup_export_password: String::new(),
            backup_export_confirm: String::new(),
            backup_import_path: String::new(),
            backup_import_password: String::new(),
            backup_import_replace: false,
            busy: false,
            feedback: None,
        }
    }

    /// Zeroize all password/passphrase buffers in the settings form.
    pub fn clear_secrets(&mut self) {
        self.new_password.zeroize();
        self.confirm_new_password.zeroize();
        self.backup_export_password.zeroize();
        self.backup_export_confirm.zeroize();
        self.backup_import_password.zeroize();
    }
}

impl Drop for SettingsForm {
    fn drop(&mut self) {
        self.clear_secrets();
    }
}

impl fmt::Debug for SettingsForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsForm")
            .field("new_password", &"[REDACTED]")
            .field("confirm_new_password", &"[REDACTED]")
            .field("backup_export_path", &self.backup_export_path)
            .field("backup_export_password", &"[REDACTED]")
            .field("backup_export_confirm", &"[REDACTED]")
            .field("backup_import_path", &self.backup_import_path)
            .field("backup_import_password", &"[REDACTED]")
            .field("backup_import_replace", &self.backup_import_replace)
            .field("busy", &self.busy)
            .field("feedback", &self.feedback)
            .finish()
    }
}

/// Form backing the Edit Account modal.
#[derive(Debug, Clone)]
pub struct EditAccountForm {
    pub id: AccountId,
    pub username: String,
    pub user_id: u64,
    pub alias: String,
    pub notes: String,
    pub group_id: Option<String>,
    pub tags_input: String,
}

impl EditAccountForm {
    pub fn from_account(account: &AccountRecord) -> Self {
        let tags_input = account
            .tags
            .iter()
            .map(Tag::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        Self {
            id: account.id.clone(),
            username: account.username.clone(),
            user_id: account.user_id,
            alias: account.alias.clone().unwrap_or_default(),
            notes: account.notes.clone(),
            group_id: account.group_id.clone(),
            tags_input,
        }
    }
}

/// Form backing backup restore from the unlock/first-run screen.
pub struct RestoreBackupForm {
    pub path: String,
    pub backup_password: String,
    pub vault_password: String,
    pub vault_password_confirm: String,
    pub target_mode: ProtectorMode,
    pub error: Option<String>,
    pub submitting: bool,
}

impl RestoreBackupForm {
    pub fn new(dpapi_available: bool) -> Self {
        Self {
            path: String::new(),
            backup_password: String::new(),
            vault_password: String::new(),
            vault_password_confirm: String::new(),
            target_mode: if dpapi_available {
                ProtectorMode::Dpapi
            } else {
                ProtectorMode::Password
            },
            error: None,
            submitting: false,
        }
    }

    pub fn clear_secrets(&mut self) {
        self.backup_password.zeroize();
        self.vault_password.zeroize();
        self.vault_password_confirm.zeroize();
    }
}

impl Drop for RestoreBackupForm {
    fn drop(&mut self) {
        self.clear_secrets();
    }
}

impl fmt::Debug for RestoreBackupForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestoreBackupForm")
            .field("path", &self.path)
            .field("backup_password", &"[REDACTED]")
            .field("vault_password", &"[REDACTED]")
            .field("vault_password_confirm", &"[REDACTED]")
            .field("target_mode", &self.target_mode)
            .field("error", &self.error)
            .field("submitting", &self.submitting)
            .finish()
    }
}

/// Default capacity cap for the in-memory avatar headshot cache.
pub const MAX_AVATAR_CACHE_ENTRIES: usize = 256;

/// Human-readable label for a [`TileLayout`].
pub const fn tile_layout_label(layout: TileLayout) -> &'static str {
    match layout {
        TileLayout::Grid => "Grid",
        TileLayout::Horizontal => "Horizontal",
        TileLayout::Vertical => "Vertical",
        TileLayout::Cascade => "Cascade",
    }
}

/// All supported window tiling layouts in UI order.
pub const ALL_TILE_LAYOUTS: [TileLayout; 4] = [
    TileLayout::Grid,
    TileLayout::Horizontal,
    TileLayout::Vertical,
    TileLayout::Cascade,
];

/// Cached avatar headshot metadata (URL and status only; no image bytes or secrets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedAvatarHeadshot {
    pub user_id: u64,
    pub state: String,
    pub image_url: Option<String>,
    pub fetched_at_unix: i64,
}

/// Bounded in-memory FIFO/LRU cache for avatar headshot metadata.
#[derive(Debug, Clone)]
pub struct AvatarHeadshotCache {
    max_entries: usize,
    entries: HashMap<u64, CachedAvatarHeadshot>,
    order: VecDeque<u64>,
}

impl Default for AvatarHeadshotCache {
    fn default() -> Self {
        Self::with_capacity(MAX_AVATAR_CACHE_ENTRIES)
    }
}

impl AvatarHeadshotCache {
    /// Create a cache capped at `max_entries` (minimum 1 to keep eviction logic simple).
    pub fn with_capacity(max_entries: usize) -> Self {
        let cap = max_entries.max(1);
        Self {
            max_entries: cap,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Maximum number of entries retained before evicting oldest entries.
    pub fn capacity(&self) -> usize {
        self.max_entries
    }

    /// Number of currently cached entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no entries are cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up a cached headshot without altering eviction order.
    pub fn peek(&self, user_id: u64) -> Option<&CachedAvatarHeadshot> {
        self.entries.get(&user_id)
    }

    /// Insert or refresh a headshot entry, returning `true` if an older entry was evicted.
    pub fn insert(&mut self, entry: CachedAvatarHeadshot) -> bool {
        let user_id = entry.user_id;
        let existed = self.entries.insert(user_id, entry).is_some();
        if existed {
            self.order.retain(|&id| id != user_id);
        }
        self.order.push_back(user_id);

        let mut evicted = false;
        while self.entries.len() > self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
                evicted = true;
            } else {
                break;
            }
        }
        evicted
    }

    /// Return user IDs that are not yet cached (deduplicated, preserving order).
    pub fn missing_user_ids(&self, user_ids: &[u64]) -> Vec<u64> {
        let mut seen = BTreeSet::new();
        let mut missing = Vec::new();
        for &id in user_ids {
            if !self.entries.contains_key(&id) && seen.insert(id) {
                missing.push(id);
            }
        }
        missing
    }

    /// Clear all cached avatar headshot metadata.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

/// Live status of the opt-in `ROBLOX_singletonMutex` multi-instance guard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum MultiInstanceStatus {
    #[default]
    Disabled,
    Acquiring,
    Active,
    AlreadyRunning,
    Unavailable(String),
}

impl MultiInstanceStatus {
    /// Short badge label suitable for toolbar status pills.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Disabled => "Multi: Off",
            Self::Acquiring => "Multi: Starting...",
            Self::Active => "Multi: Active",
            Self::AlreadyRunning => "Multi: Busy (Roblox running)",
            Self::Unavailable(_) => "Multi: Unavailable",
        }
    }
}

/// Non-secret account reference passed to launch commands and outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchAccountRef {
    pub account_id: AccountId,
    pub user_id: u64,
    pub username: String,
}

/// Per-account result from a single or batch launch attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub account_id: AccountId,
    pub user_id: u64,
    pub username: String,
    pub result: Result<(), String>,
}

/// Input tab for the Launch modal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LaunchMode {
    #[default]
    Place,
    PrivateServerLink,
}

/// Form backing the one-click / batch Launch modal.
///
/// Redacts `private_link_input` in [`fmt::Debug`] and zeroizes it on clear/drop because
/// private server URLs contain link/access codes.
#[derive(Default)]
pub struct LaunchForm {
    pub targets: Vec<LaunchAccountRef>,
    pub mode: LaunchMode,
    pub place_id_input: String,
    pub job_id_input: String,
    pub private_link_input: String,
    pub error: Option<String>,
    pub submitting: bool,
    pub outcomes: Vec<LaunchOutcome>,
}

impl LaunchForm {
    /// Open the form for one or more selected accounts while keeping the last PlaceId handy.
    pub fn open_for(&mut self, targets: Vec<LaunchAccountRef>) {
        self.targets = targets;
        self.error = None;
        self.submitting = false;
        self.outcomes.clear();
    }

    /// Zeroize the private server link buffer immediately.
    pub fn clear_sensitive(&mut self) {
        self.private_link_input.zeroize();
    }

    /// Reset transient state when closing the modal.
    pub fn close_and_clear(&mut self) {
        self.clear_sensitive();
        self.targets.clear();
        self.error = None;
        self.submitting = false;
        self.outcomes.clear();
    }

    /// Validate form fields and construct a [`LaunchTarget`].
    pub fn build_target(&self) -> Result<LaunchTarget, String> {
        match self.mode {
            LaunchMode::Place => {
                let raw_place = self.place_id_input.trim();
                if raw_place.is_empty() {
                    return Err("Place ID is required.".to_owned());
                }
                let place_id = raw_place
                    .parse::<u64>()
                    .ok()
                    .filter(|&id| id > 0)
                    .ok_or_else(|| "Place ID must be a positive integer.".to_owned())?;
                let job_id = self.job_id_input.trim();
                if job_id.is_empty() {
                    Ok(LaunchTarget::PlaceId { place_id })
                } else {
                    if job_id.bytes().any(|b| b <= 0x20 || b == 0x7f) {
                        return Err(
                            "Job ID must not contain whitespace or control characters.".to_owned()
                        );
                    }
                    Ok(LaunchTarget::PlaceJob {
                        place_id,
                        job_id: job_id.to_owned(),
                    })
                }
            }
            LaunchMode::PrivateServerLink => {
                parse_private_server_link(&self.private_link_input).map_err(|err| err.to_string())
            }
        }
    }
}

impl Drop for LaunchForm {
    fn drop(&mut self) {
        self.clear_sensitive();
    }
}

impl fmt::Debug for LaunchForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchForm")
            .field("targets_len", &self.targets.len())
            .field("mode", &self.mode)
            .field("place_id_input", &self.place_id_input)
            .field("job_id_input", &self.job_id_input)
            .field("private_link_input", &"[REDACTED]")
            .field("error", &self.error)
            .field("submitting", &self.submitting)
            .field("outcomes_len", &self.outcomes.len())
            .finish()
    }
}

/// Target monitor selection for window tiling (resolved via `MonitorFromPoint`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MonitorTarget {
    #[default]
    Primary,
    CustomPoint,
}

impl MonitorTarget {
    /// Display label for the monitor selector.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Primary => "Primary (0, 0)",
            Self::CustomPoint => "Custom point",
        }
    }
}

/// State backing the Window Tiling toolbar/panel.
#[derive(Debug, Clone)]
pub struct TilingState {
    pub expanded: bool,
    pub window_count: Option<usize>,
    pub window_error: Option<String>,
    pub monitor_target: MonitorTarget,
    pub custom_x_input: String,
    pub custom_y_input: String,
    pub layout: TileLayout,
    pub gap_px: i32,
    pub busy: bool,
    pub last_status: Option<StatusNotice>,
}

impl Default for TilingState {
    fn default() -> Self {
        Self {
            expanded: false,
            window_count: None,
            window_error: None,
            monitor_target: MonitorTarget::Primary,
            custom_x_input: "0".to_owned(),
            custom_y_input: "0".to_owned(),
            layout: TileLayout::default(),
            gap_px: 4,
            busy: false,
            last_status: None,
        }
    }
}

impl TilingState {
    /// Resolve the `(x, y)` monitor point used with `MonitorFromPoint`.
    pub fn resolve_monitor_point(&self) -> Result<(i32, i32), &'static str> {
        match self.monitor_target {
            MonitorTarget::Primary => Ok((0, 0)),
            MonitorTarget::CustomPoint => {
                let x = self
                    .custom_x_input
                    .trim()
                    .parse::<i32>()
                    .map_err(|_| "Monitor X coordinate must be an integer.")?;
                let y = self
                    .custom_y_input
                    .trim()
                    .parse::<i32>()
                    .map_err(|_| "Monitor Y coordinate must be an integer.")?;
                Ok((x, y))
            }
        }
    }
}

/// Tracks manual/periodic presence polling state and HTTP 429 rate-limit backoff.
#[derive(Debug, Clone, Default)]
pub struct PresenceStatus {
    pub refreshing: bool,
    pub last_refreshed_unix: Option<i64>,
    pub rate_limited_until: Option<Instant>,
    pub rate_limit_retry_ms: Option<u64>,
    pub last_error: Option<String>,
    pub next_auto_poll_at: Option<Instant>,
}

impl PresenceStatus {
    /// Returns `true` if a rate-limit cooldown is still active at `now`.
    pub fn is_rate_limited(&self, now: Instant) -> bool {
        self.rate_limited_until.is_some_and(|until| now < until)
    }

    /// Remaining cooldown seconds rounded up, or `0` if not rate-limited.
    pub fn remaining_rate_limit_secs(&self, now: Instant) -> u64 {
        let Some(until) = self.rate_limited_until else {
            return 0;
        };
        if now >= until {
            return 0;
        }
        let rem = until.duration_since(now);
        rem.as_secs() + u64::from(rem.subsec_nanos() > 0)
    }

    /// Record a rate-limit response and postpone automatic polling accordingly.
    pub fn apply_rate_limit(&mut self, now: Instant, retry_after_ms: u64) {
        let cooldown = Duration::from_millis(retry_after_ms.max(1_000));
        self.rate_limited_until = Some(now + cooldown);
        self.rate_limit_retry_ms = Some(retry_after_ms);
        self.next_auto_poll_at = Some(now + cooldown);
    }

    /// Clear any active rate-limit indicator after a successful presence refresh.
    pub fn clear_rate_limit(&mut self) {
        self.rate_limited_until = None;
        self.rate_limit_retry_ms = None;
    }

    /// Schedule the next automatic presence refresh if `poll_seconds > 0`.
    pub fn schedule_next_poll(&mut self, now: Instant, poll_seconds: u64) {
        if poll_seconds == 0 {
            self.next_auto_poll_at = None;
        } else {
            self.next_auto_poll_at = Some(now + Duration::from_secs(poll_seconds));
        }
    }

    /// Returns `true` when automatic polling is due at `now`.
    pub fn is_auto_poll_due(&self, now: Instant, poll_seconds: u64) -> bool {
        if poll_seconds == 0 || self.refreshing || self.is_rate_limited(now) {
            return false;
        }
        self.next_auto_poll_at.is_some_and(|due| now >= due)
    }
}

/// Active modal dialog shown over the main shell.
#[derive(Debug, Default)]
pub enum ActiveModal {
    #[default]
    None,
    Import,
    Launch,
    Settings,
    EditAccount(EditAccountForm),
    ConfirmDelete(Vec<AccountId>),
    NewGroup {
        name: String,
        error: Option<String>,
    },
    JoinUser {
        user_id_input: String,
        error: Option<String>,
    },
    RestoreBackup(RestoreBackupForm),
    ConfirmWipe,
    ConfirmLaunch {
        target: LaunchTarget,
        place_id: Option<u64>,
        account_count: usize,
        label: String,
    },
}

/// Tracks user inactivity for automatic vault locking.
#[derive(Debug, Clone)]
pub struct IdleTracker {
    last_activity: Instant,
}

impl IdleTracker {
    pub fn new(now: Instant) -> Self {
        Self { last_activity: now }
    }

    /// Record user activity at `now`.
    pub fn record_activity(&mut self, now: Instant) {
        self.last_activity = now;
    }

    /// Returns `true` if `auto_lock_minutes > 0` and idle duration reached the timeout.
    pub fn is_timed_out(&self, now: Instant, auto_lock_minutes: u32) -> bool {
        if auto_lock_minutes == 0 {
            return false;
        }
        let timeout = Duration::from_secs(u64::from(auto_lock_minutes) * 60);
        now.saturating_duration_since(self.last_activity) >= timeout
    }

    /// Remaining duration before auto-lock fires, or `None` if disabled.
    pub fn remaining(&self, now: Instant, auto_lock_minutes: u32) -> Option<Duration> {
        if auto_lock_minutes == 0 {
            return None;
        }
        let timeout = Duration::from_secs(u64::from(auto_lock_minutes) * 60);
        let elapsed = now.saturating_duration_since(self.last_activity);
        Some(timeout.saturating_sub(elapsed))
    }
}

/// Inline dialog action inside the Settings -> Themes editor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ThemeDialogMode {
    #[default]
    None,
    New {
        name: String,
    },
    Rename {
        name: String,
    },
    ImportJson {
        json: String,
    },
    ExportJson {
        json: String,
    },
}

/// Editable draft state for the 19-token Theme Editor.
#[derive(Debug, Clone)]
pub struct ThemeEditorState {
    pub draft: crate::theme::ThemeDefinition,
    pub dirty: bool,
    pub show_advanced: bool,
    pub hex_inputs: [String; 19],
    pub dialog: ThemeDialogMode,
    pub notice: Option<StatusNotice>,
}

impl ThemeEditorState {
    pub fn from_definition(def: crate::theme::ThemeDefinition) -> Self {
        let mut s = Self {
            draft: def,
            dirty: false,
            show_advanced: false,
            hex_inputs: std::array::from_fn(|_| String::new()),
            dialog: ThemeDialogMode::None,
            notice: None,
        };
        s.sync_hex_inputs();
        s
    }

    pub fn load(&mut self, def: crate::theme::ThemeDefinition) {
        self.draft = def;
        self.dirty = false;
        self.notice = None;
        self.sync_hex_inputs();
    }

    /// Populate all 19 hex input buffers from the resolved palette of `self.draft`.
    pub fn sync_hex_inputs(&mut self) {
        let resolved =
            crate::theme::ThemePalette::from_definition(&self.draft, ram_core::ThemeId::DarkSlate);
        for (idx, role) in crate::theme::ColorRole::ALL.into_iter().enumerate() {
            self.hex_inputs[idx] = crate::theme::color_to_hex(resolved.role_color(role));
        }
    }

    pub fn set_role_hex(&mut self, role: crate::theme::ColorRole, hex: String) {
        if let Some(idx) = crate::theme::ColorRole::ALL.iter().position(|r| *r == role) {
            self.hex_inputs[idx] = hex.clone();
        }
        if crate::theme::parse_hex_color(&hex).is_some() {
            let normalized = crate::theme::color_to_hex(
                crate::theme::parse_hex_color(&hex).unwrap_or(egui::Color32::BLACK),
            );
            if role.is_derived() {
                self.draft.overrides.set(role, Some(normalized));
            } else {
                self.draft.base.set(role, normalized);
            }
            self.dirty = true;
            // Re-sync un-overridden derived roles when a base token changes.
            if !role.is_derived() {
                self.sync_hex_inputs();
            }
        }
    }

    pub fn reset_role(&mut self, role: crate::theme::ColorRole) {
        if role.is_derived() {
            self.draft.overrides.set(role, None);
        } else {
            let base_preset = crate::theme::builtin_preset(&self.draft.name)
                .unwrap_or_else(|| crate::theme::BUILTIN_PRESETS[0].to_definition());
            if let Some(hex) = base_preset.base.get(role) {
                self.draft.base.set(role, hex.to_owned());
            }
        }
        self.dirty = true;
        self.sync_hex_inputs();
    }
}

/// Complete headless state for `ram-app`.
pub struct AppState {
    pub data_dir: PathBuf,
    pub vault_path: PathBuf,
    pub dpapi_available: bool,
    pub stage: VaultStage,
    pub payload: Option<VaultPayload>,
    pub filter: AccountFilter,
    pub selected: BTreeSet<AccountId>,
    pub density: RowDensity,
    pub active_modal: ActiveModal,
    pub unlock_form: UnlockForm,
    pub import_form: ImportForm,
    pub launch_form: LaunchForm,
    pub settings_form: SettingsForm,
    pub multi_instance_status: MultiInstanceStatus,
    pub tiling: TilingState,
    pub presence: PresenceStatus,
    pub avatar_cache: AvatarHeadshotCache,
    pub notice: Option<StatusNotice>,
    pub idle: IdleTracker,
    pub dirty: bool,
    pub saving: bool,
    pub active_theme: ThemeId,
    pub active_tab: NavTab,
    pub quick_join: QuickJoinForm,
    pub activity_log: VecDeque<ActivityLogEntry>,
    pub focus_search_requested: bool,
    pub show_crypto_details: bool,
    pub ui_prefs: crate::ui_prefs::UiPreferences,
    pub settings_sub_tab: crate::ui_prefs::SettingsSubTab,
    pub theme_editor: ThemeEditorState,
    pub manual_order: bool,
    pub search_debounce_deadline: Option<Instant>,
    pub last_tab_switch_at: Instant,
    pub last_settings_tab_switch_at: Instant,
    pub splash_started_at: Instant,
    pub splash_fade_started_at: Option<Instant>,
    pub splash_done: bool,
}

impl AppState {
    /// Construct a fresh application state starting in [`VaultStage::Inspecting`].
    pub fn new(
        data_dir: PathBuf,
        vault_path: PathBuf,
        dpapi_available: bool,
        default_backup_export_path: String,
        now: Instant,
    ) -> Self {
        let ui_prefs = crate::ui_prefs::load_ui_prefs(&data_dir);
        let initial_def = ui_prefs.active_theme_def();
        let theme_editor = ThemeEditorState::from_definition(initial_def);
        Self {
            data_dir,
            vault_path,
            dpapi_available,
            stage: VaultStage::Inspecting,
            payload: None,
            filter: AccountFilter::default(),
            selected: BTreeSet::new(),
            density: RowDensity::default(),
            active_modal: ActiveModal::None,
            unlock_form: UnlockForm::new(dpapi_available),
            import_form: ImportForm::default(),
            launch_form: LaunchForm::default(),
            settings_form: SettingsForm::new(default_backup_export_path),
            multi_instance_status: MultiInstanceStatus::Disabled,
            tiling: TilingState::default(),
            presence: PresenceStatus::default(),
            avatar_cache: AvatarHeadshotCache::default(),
            notice: None,
            idle: IdleTracker::new(now),
            dirty: false,
            saving: false,
            active_theme: ThemeId::default(),
            active_tab: NavTab::default(),
            quick_join: QuickJoinForm::default(),
            activity_log: VecDeque::new(),
            focus_search_requested: false,
            show_crypto_details: false,
            ui_prefs,
            settings_sub_tab: crate::ui_prefs::SettingsSubTab::default(),
            theme_editor,
            manual_order: false,
            search_debounce_deadline: None,
            last_tab_switch_at: now,
            last_settings_tab_switch_at: now,
            splash_started_at: now,
            splash_fade_started_at: None,
            splash_done: false,
        }
    }

    /// Return the currently active theme (vault setting when unlocked, default otherwise).
    pub fn current_theme(&self) -> ThemeId {
        self.payload
            .as_ref()
            .map_or(self.active_theme, |p| p.settings.theme)
    }

    /// Update the active theme and mark the vault dirty if unlocked.
    pub fn set_theme(&mut self, theme: ThemeId) {
        self.active_theme = theme;
        if let Some(payload) = &mut self.payload
            && payload.settings.theme != theme
        {
            payload.settings.theme = theme;
            self.dirty = true;
        }
    }

    /// Transition into unlocked state with decrypted `payload`.
    pub fn apply_unlock_success(
        &mut self,
        mode: ProtectorMode,
        payload: VaultPayload,
        now: Instant,
    ) {
        self.active_theme = payload.settings.theme;
        self.tiling.layout = payload.settings.default_tile_layout;
        self.tiling.gap_px = payload.settings.tile_gap_px.clamp(0, 64);
        let poll_seconds = payload.settings.presence_poll_seconds;
        self.payload = Some(payload);
        self.stage = VaultStage::Unlocked { mode };
        self.unlock_form.clear_secrets();
        self.unlock_form.error = None;
        self.unlock_form.submitting = false;
        self.active_modal = ActiveModal::None;
        self.selected.clear();
        self.dirty = false;
        self.saving = false;
        self.presence = PresenceStatus::default();
        self.presence.schedule_next_poll(now, poll_seconds);
        self.idle.record_activity(now);
    }

    /// Lock the vault immediately, explicitly zeroizing every in-memory cookie and secret buffer.
    pub fn lock(&mut self) {
        let next_stage = match self.stage {
            VaultStage::Unlocked { mode } | VaultStage::Locked { mode } => {
                VaultStage::Locked { mode }
            }
            VaultStage::FirstRun => VaultStage::FirstRun,
            VaultStage::Inspecting => VaultStage::Inspecting,
        };

        if let Some(mut payload) = self.payload.take() {
            for account in &mut payload.accounts {
                account.cookie.clear();
            }
        }

        self.stage = next_stage;
        self.selected.clear();
        self.unlock_form.clear_secrets();
        self.unlock_form.error = None;
        self.unlock_form.submitting = false;
        self.import_form.reset_and_clear();
        self.import_form.outcomes.clear();
        self.launch_form.close_and_clear();
        self.quick_join.clear_sensitive();
        self.quick_join.submitting = false;
        self.quick_join.error = None;
        self.settings_form.clear_secrets();
        self.settings_form.busy = false;
        self.settings_form.feedback = None;
        self.presence = PresenceStatus::default();
        self.avatar_cache.clear();
        self.active_modal = ActiveModal::None;
        self.dirty = false;
        self.saving = false;
    }

    /// Append a redacted entry to the bounded in-memory Console log.
    pub fn log_activity(&mut self, kind: NoticeKind, message: impl Into<String>, now_unix: i64) {
        let sanitized = crate::logging::redact_cookie_like(&message.into());
        if sanitized.is_empty() {
            return;
        }
        if self.activity_log.len() >= MAX_ACTIVITY_LOG_ENTRIES {
            self.activity_log.pop_front();
        }
        self.activity_log.push_back(ActivityLogEntry {
            timestamp_unix: now_unix,
            kind,
            message: sanitized,
        });
    }

    /// Return the resolved 19-token [`ThemePalette`] from the active theme definition.
    pub fn active_palette(&self) -> crate::theme::ThemePalette {
        let def = if self.theme_editor.dirty {
            &self.theme_editor.draft
        } else {
            &self.ui_prefs.active_theme_def()
        };
        let legacy = if def.name.eq_ignore_ascii_case("Midnight") {
            ThemeId::Midnight
        } else if def.name.eq_ignore_ascii_case("Light") {
            ThemeId::Light
        } else {
            ThemeId::DarkSlate
        };
        crate::theme::ThemePalette::from_definition(def, legacy)
    }

    /// Persist non-secret UI preferences (`ui-settings.json`) to `data_dir`.
    pub fn persist_ui_prefs(&self) -> Result<(), String> {
        crate::ui_prefs::save_ui_prefs(&self.data_dir, &self.ui_prefs)
    }

    /// Remember a recently launched place at the front of `settings.recent_places` (deduped).
    pub fn record_recent_place(&mut self, place_id: u64, label: Option<String>) {
        if place_id == 0 {
            return;
        }
        let max_recent = self.ui_prefs.max_recent_games.clamp(5, 50);
        let Some(payload) = &mut self.payload else {
            return;
        };
        let existing_label = payload
            .settings
            .recent_places
            .iter()
            .find(|p| p.place_id == place_id)
            .and_then(|p| p.label.clone());
        payload
            .settings
            .recent_places
            .retain(|p| p.place_id != place_id);
        let chosen_label = label.filter(|s| !s.trim().is_empty()).or(existing_label);
        payload.settings.recent_places.insert(
            0,
            ram_core::RecentPlace {
                place_id,
                label: chosen_label,
            },
        );
        payload.settings.recent_places.truncate(max_recent);
        self.dirty = true;
    }

    /// Return the first selected account (in vault order) for single-account actions.
    pub fn primary_selected_account(&self) -> Option<&AccountRecord> {
        let payload = self.payload.as_ref()?;
        payload
            .accounts
            .iter()
            .find(|a| self.selected.contains(&a.id))
    }

    /// Check idle timeout and lock the vault automatically if expired.
    ///
    /// Returns `true` if auto-lock triggered.
    pub fn check_auto_lock(&mut self, now: Instant) -> bool {
        let auto_lock_minutes = match (&self.stage, &self.payload) {
            (VaultStage::Unlocked { .. }, Some(payload)) => payload.settings.auto_lock_minutes,
            _ => return false,
        };

        if self.idle.is_timed_out(now, auto_lock_minutes) {
            self.lock();
            self.notice = Some(StatusNotice::info(
                "Vault locked automatically after idle timeout.",
            ));
            return true;
        }
        false
    }

    /// Apply validated import results into the unlocked vault, deduplicating by `user_id`.
    pub fn apply_import_results(
        &mut self,
        validated: Vec<(usize, AuthenticatedUser, SecretString)>,
        failures: Vec<(usize, String)>,
        group_id: Option<String>,
        tags: Vec<Tag>,
        single_alias: Option<String>,
        now_unix: i64,
    ) -> Vec<ImportItemOutcome> {
        let mut outcomes = Vec::with_capacity(validated.len() + failures.len());
        let mut changed = false;

        let alias_override = single_alias
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty());

        if let Some(payload) = &mut self.payload {
            for (index, user, cookie) in validated {
                let outcome = if let Some(existing) =
                    payload.accounts.iter_mut().find(|a| a.user_id == user.id)
                {
                    existing.username = user.name.clone();
                    existing.display_name = if user.display_name.is_empty() {
                        None
                    } else {
                        Some(user.display_name.clone())
                    };
                    existing.cookie = cookie;
                    if let Some(alias) = &alias_override {
                        existing.alias = Some(alias.clone());
                    }
                    if group_id.is_some() {
                        existing.group_id = group_id.clone();
                    }
                    for tag in &tags {
                        if !existing.tags.contains(tag) {
                            existing.tags.push(tag.clone());
                        }
                    }
                    existing.updated_at_unix = now_unix;
                    changed = true;
                    ImportItemOutcome {
                        index,
                        result: Ok(ImportSuccessSummary {
                            user_id: user.id,
                            username: user.name,
                            updated_existing: true,
                        }),
                    }
                } else {
                    let record = AccountRecord {
                        id: AccountId::new(format!("u-{}", user.id)),
                        user_id: user.id,
                        username: user.name.clone(),
                        display_name: if user.display_name.is_empty() {
                            None
                        } else {
                            Some(user.display_name.clone())
                        },
                        alias: alias_override.clone(),
                        notes: String::new(),
                        group_id: group_id.clone(),
                        tags: tags.clone(),
                        cookie,
                        presence: PresenceState::Offline,
                        created_at_unix: now_unix,
                        updated_at_unix: now_unix,
                        last_launched_unix: None,
                    };
                    payload.accounts.push(record);
                    changed = true;
                    ImportItemOutcome {
                        index,
                        result: Ok(ImportSuccessSummary {
                            user_id: user.id,
                            username: user.name,
                            updated_existing: false,
                        }),
                    }
                };
                outcomes.push(outcome);
            }
        }

        for (index, err) in failures {
            outcomes.push(ImportItemOutcome {
                index,
                result: Err(err),
            });
        }

        outcomes.sort_by_key(|o| o.index);
        if changed {
            self.dirty = true;
        }
        self.import_form.submitting = false;
        self.import_form.outcomes = outcomes.clone();
        outcomes
    }

    /// Apply edits from [`EditAccountForm`] to the matching account record.
    pub fn apply_account_edit(&mut self, edit: &EditAccountForm, now_unix: i64) -> bool {
        let Some(payload) = &mut self.payload else {
            return false;
        };
        let Some(account) = payload.accounts.iter_mut().find(|a| a.id == edit.id) else {
            return false;
        };

        let trimmed_alias = edit.alias.trim();
        account.alias = if trimmed_alias.is_empty() {
            None
        } else {
            Some(trimmed_alias.to_owned())
        };
        account.notes = edit.notes.trim().to_owned();
        account.group_id = edit.group_id.clone();
        account.tags = parse_tags(&edit.tags_input);
        account.updated_at_unix = now_unix;
        self.dirty = true;
        true
    }

    /// Delete all accounts whose IDs appear in `ids`, zeroizing their cookies first.
    pub fn delete_accounts(&mut self, ids: &[AccountId]) -> usize {
        let Some(payload) = &mut self.payload else {
            return 0;
        };
        let before = payload.accounts.len();
        let id_set: BTreeSet<&AccountId> = ids.iter().collect();

        let mut kept = Vec::with_capacity(before);
        for mut account in payload.accounts.drain(..) {
            if id_set.contains(&account.id) {
                account.cookie.clear();
                self.selected.remove(&account.id);
            } else {
                kept.push(account);
            }
        }
        payload.accounts = kept;
        let removed = before.saturating_sub(payload.accounts.len());
        if removed > 0 {
            self.dirty = true;
        }
        removed
    }

    /// Create a new account group with a normalized, unique name.
    pub fn create_group(&mut self, raw_name: &str) -> Result<AccountGroup, &'static str> {
        let name = raw_name.trim();
        if name.is_empty() {
            return Err("Group name cannot be empty.");
        }
        let Some(payload) = &mut self.payload else {
            return Err("Vault is locked.");
        };
        if payload
            .groups
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(name))
        {
            return Err("A group with this name already exists.");
        }

        let base_id = slugify_group_id(name);
        let mut id = base_id.clone();
        let mut suffix = 2usize;
        while payload.groups.iter().any(|g| g.id == id) {
            id = format!("{base_id}-{suffix}");
            suffix += 1;
        }

        let group = AccountGroup {
            id,
            name: name.to_owned(),
            color_hex: None,
        };
        payload.groups.push(group.clone());
        self.dirty = true;
        Ok(group)
    }

    /// Merge accounts and groups from an imported backup into the current vault by `user_id`.
    ///
    /// Returns `(added_accounts, updated_accounts)`.
    pub fn merge_backup_payload(&mut self, incoming: VaultPayload) -> (usize, usize) {
        let Some(payload) = &mut self.payload else {
            return (0, 0);
        };

        for group in incoming.groups {
            if !payload.groups.iter().any(|g| g.id == group.id) {
                payload.groups.push(group);
            }
        }

        let mut added = 0usize;
        let mut updated = 0usize;
        for account in incoming.accounts {
            if let Some(existing) = payload
                .accounts
                .iter_mut()
                .find(|a| a.user_id == account.user_id)
            {
                existing.cookie = account.cookie;
                existing.username = account.username;
                existing.display_name = account.display_name;
                if existing.alias.is_none() {
                    existing.alias = account.alias;
                }
                if existing.notes.is_empty() {
                    existing.notes = account.notes;
                }
                if existing.group_id.is_none() {
                    existing.group_id = account.group_id;
                }
                for tag in account.tags {
                    if !existing.tags.contains(&tag) {
                        existing.tags.push(tag);
                    }
                }
                existing.updated_at_unix = existing.updated_at_unix.max(account.updated_at_unix);
                updated += 1;
            } else {
                payload.accounts.push(account);
                added += 1;
            }
        }

        if added > 0 || updated > 0 {
            self.dirty = true;
        }
        (added, updated)
    }

    /// Replace the active vault payload with an imported backup payload.
    pub fn replace_backup_payload(&mut self, incoming: VaultPayload) {
        if let Some(mut old) = self.payload.replace(incoming) {
            for acc in &mut old.accounts {
                acc.cookie.clear();
            }
        }
        if let Some(payload) = &self.payload {
            self.active_theme = payload.settings.theme;
        }
        self.selected.clear();
        self.filter.clear_filters();
        self.dirty = true;
    }

    /// Return all unique tags present across accounts in sorted order.
    pub fn all_tags(&self) -> Vec<Tag> {
        let mut set = BTreeSet::new();
        if let Some(payload) = &self.payload {
            for account in &payload.accounts {
                for tag in &account.tags {
                    set.insert(tag.clone());
                }
            }
        }
        set.into_iter().collect()
    }

    /// Resolve a group ID to its human-readable name.
    pub fn group_name(&self, group_id: Option<&str>) -> Option<&str> {
        let id = group_id?;
        self.payload
            .as_ref()?
            .groups
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.name.as_str())
    }

    /// Compute the filtered and sorted indices of currently visible accounts.
    pub fn visible_account_indices(&self) -> Vec<usize> {
        let Some(payload) = &self.payload else {
            return Vec::new();
        };
        if self.manual_order {
            let group_lookup = |id: Option<&str>| -> Option<&str> {
                let id = id?;
                payload
                    .groups
                    .iter()
                    .find(|g| g.id == id)
                    .map(|g| g.name.as_str())
            };
            payload
                .accounts
                .iter()
                .enumerate()
                .filter(|(_, acc)| {
                    self.filter
                        .matches(acc, group_lookup(acc.group_id.as_deref()))
                })
                .map(|(i, _)| i)
                .collect()
        } else {
            self.filter
                .filter_and_sort(&payload.accounts, &payload.groups)
        }
    }

    /// Reorder the accounts matching `drag_ids` so they appear before `insert_at` inside
    /// `payload.accounts` (when reordering from the full visible list), enabling `manual_order`.
    pub fn reorder_accounts_to_slot(
        &mut self,
        drag_ids: &[AccountId],
        insert_before_account_idx: usize,
    ) -> bool {
        let Some(payload) = &mut self.payload else {
            return false;
        };
        let selected_indices: Vec<usize> = payload
            .accounts
            .iter()
            .enumerate()
            .filter(|(_, acc)| drag_ids.contains(&acc.id))
            .map(|(i, _)| i)
            .collect();
        let insert_at = insert_before_account_idx.min(payload.accounts.len());
        let moved = crate::ui_prefs::move_selected_indices(
            &mut payload.accounts,
            &selected_indices,
            insert_at,
        );
        if moved {
            self.manual_order = true;
            self.dirty = true;
        }
        moved
    }

    /// Toggle selection of all currently visible accounts.
    pub fn toggle_select_all_visible(&mut self) {
        let visible_ids: Vec<AccountId> = match &self.payload {
            Some(payload) => self
                .filter
                .filter_and_sort(&payload.accounts, &payload.groups)
                .into_iter()
                .map(|i| payload.accounts[i].id.clone())
                .collect(),
            None => return,
        };

        if visible_ids.is_empty() {
            return;
        }

        let all_selected = visible_ids.iter().all(|id| self.selected.contains(id));
        if all_selected {
            for id in &visible_ids {
                self.selected.remove(id);
            }
        } else {
            for id in visible_ids {
                self.selected.insert(id);
            }
        }
    }

    /// Return launch references for all currently selected accounts, preserving table order.
    pub fn selected_launch_refs(&self) -> Vec<LaunchAccountRef> {
        let Some(payload) = &self.payload else {
            return Vec::new();
        };
        payload
            .accounts
            .iter()
            .filter(|a| self.selected.contains(&a.id))
            .map(|a| LaunchAccountRef {
                account_id: a.id.clone(),
                user_id: a.user_id,
                username: a.username.clone(),
            })
            .collect()
    }

    /// Return all Roblox user IDs currently stored in the unlocked vault.
    pub fn all_user_ids(&self) -> Vec<u64> {
        let Some(payload) = &self.payload else {
            return Vec::new();
        };
        payload.accounts.iter().map(|a| a.user_id).collect()
    }

    /// Apply launch outcomes, updating `last_launched_unix` for succeeded accounts.
    ///
    /// Returns `(succeeded_count, failed_count)`.
    pub fn apply_launch_results(
        &mut self,
        outcomes: Vec<LaunchOutcome>,
        now_unix: i64,
    ) -> (usize, usize) {
        let mut ok_count = 0usize;
        let mut err_count = 0usize;

        if let Some(payload) = &mut self.payload {
            for outcome in &outcomes {
                if outcome.result.is_ok() {
                    ok_count += 1;
                    if let Some(acc) = payload
                        .accounts
                        .iter_mut()
                        .find(|a| a.id == outcome.account_id)
                    {
                        acc.last_launched_unix = Some(now_unix);
                    }
                } else {
                    err_count += 1;
                }
            }
        } else {
            for outcome in &outcomes {
                if outcome.result.is_ok() {
                    ok_count += 1;
                } else {
                    err_count += 1;
                }
            }
        }

        if ok_count > 0 {
            self.dirty = true;
        }
        self.launch_form.submitting = false;
        self.quick_join.submitting = false;
        self.launch_form.outcomes = outcomes;
        (ok_count, err_count)
    }

    /// Apply refreshed presence entries and headshot metadata into UI state.
    pub fn apply_presence_results(
        &mut self,
        presences: Vec<UserPresence>,
        headshots: Vec<CachedAvatarHeadshot>,
        rate_limited_retry_ms: Option<u64>,
        error: Option<String>,
        updated_at_unix: i64,
        now: Instant,
    ) -> usize {
        self.presence.refreshing = false;
        let mut updated_accounts = 0usize;

        if let Some(retry_ms) = rate_limited_retry_ms {
            self.presence.apply_rate_limit(now, retry_ms);
            self.presence.last_error = error;
            return 0;
        }

        let poll_seconds = self
            .payload
            .as_ref()
            .map_or(0, |p| p.settings.presence_poll_seconds);

        if let Some(err) = error {
            self.presence.last_error = Some(err);
            self.presence.schedule_next_poll(now, poll_seconds);
            return 0;
        }

        self.presence.clear_rate_limit();
        self.presence.last_error = None;
        self.presence.last_refreshed_unix = Some(updated_at_unix);
        self.presence.schedule_next_poll(now, poll_seconds);

        if let Some(payload) = &mut self.payload {
            for item in presences {
                if let Some(acc) = payload
                    .accounts
                    .iter_mut()
                    .find(|a| a.user_id == item.user_id)
                    && acc.presence != item.presence
                {
                    acc.presence = item.presence;
                    updated_accounts += 1;
                }
            }
        }

        for hs in headshots {
            self.avatar_cache.insert(hs);
        }

        updated_accounts
    }
}

/// Validate a newly chosen master password or backup passphrase.
pub fn validate_new_password(password: &str, confirm: &str) -> Result<(), &'static str> {
    if password.is_empty() {
        return Err("Password must not be empty.");
    }
    if password.chars().count() < RECOMMENDED_MIN_PASSWORD_LEN {
        return Err("Password must be at least 8 characters.");
    }
    if password != confirm {
        return Err("Passwords do not match.");
    }
    Ok(())
}

/// Parse comma-separated tags, trimming whitespace and deduplicating case-sensitively.
pub fn parse_tags(raw: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    for piece in raw.split(',') {
        if let Some(tag) = Tag::new(piece)
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    }
    tags
}

/// Normalize a single pasted `.ROBLOSECURITY` cookie line into a [`SecretString`].
///
/// Strips surrounding whitespace and an optional `.ROBLOSECURITY=` prefix.
pub fn normalize_cookie(raw: &str) -> Option<SecretString> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let stripped = trimmed
        .strip_prefix(".ROBLOSECURITY=")
        .unwrap_or(trimmed)
        .trim();
    if stripped.is_empty() {
        return None;
    }
    Some(SecretString::new(stripped.to_owned()))
}

/// Parse multi-line bulk cookie input, preserving 1-based line numbers for redacted reporting.
pub fn parse_bulk_cookies(raw: &str) -> Vec<(usize, SecretString)> {
    raw.lines()
        .enumerate()
        .filter_map(|(idx, line)| normalize_cookie(line).map(|cookie| (idx + 1, cookie)))
        .collect()
}

fn slugify_group_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "group".to_owned()
    } else {
        trimmed.to_owned()
    }
}
