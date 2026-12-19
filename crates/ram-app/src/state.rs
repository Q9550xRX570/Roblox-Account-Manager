//! Pure-Rust headless state and view-model logic for `ram-app`.
//!
//! All filtering, sorting, selection, form validation, idle auto-lock tracking, and secret
//! clearing live here with zero `egui` dependency so they are fast to unit-test on Linux.

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ram_core::{
    AccountGroup, AccountId, AccountRecord, PresenceState, ProtectorMode, SecretString, Tag,
    ThemeId, VaultPayload,
};
use ram_roblox::AuthenticatedUser;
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

/// Human-readable label for a [`ProtectorMode`].
pub const fn protector_mode_label(mode: ProtectorMode) -> &'static str {
    match mode {
        ProtectorMode::Dpapi => "Windows DPAPI",
        ProtectorMode::Password => "Master Password",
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

/// Active modal dialog shown over the main shell.
#[derive(Debug, Default)]
pub enum ActiveModal {
    #[default]
    None,
    Import,
    Settings,
    EditAccount(EditAccountForm),
    ConfirmDelete(Vec<AccountId>),
    NewGroup {
        name: String,
        error: Option<String>,
    },
    RestoreBackup(RestoreBackupForm),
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
    pub settings_form: SettingsForm,
    pub notice: Option<StatusNotice>,
    pub idle: IdleTracker,
    pub dirty: bool,
    pub saving: bool,
    pub active_theme: ThemeId,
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
            settings_form: SettingsForm::new(default_backup_export_path),
            notice: None,
            idle: IdleTracker::new(now),
            dirty: false,
            saving: false,
            active_theme: ThemeId::default(),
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
        self.payload = Some(payload);
        self.stage = VaultStage::Unlocked { mode };
        self.unlock_form.clear_secrets();
        self.unlock_form.error = None;
        self.unlock_form.submitting = false;
        self.active_modal = ActiveModal::None;
        self.selected.clear();
        self.dirty = false;
        self.saving = false;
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
        self.settings_form.clear_secrets();
        self.settings_form.busy = false;
        self.settings_form.feedback = None;
        self.active_modal = ActiveModal::None;
        self.dirty = false;
        self.saving = false;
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
        match &self.payload {
            Some(payload) => self
                .filter
                .filter_and_sort(&payload.accounts, &payload.groups),
            None => Vec::new(),
        }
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
