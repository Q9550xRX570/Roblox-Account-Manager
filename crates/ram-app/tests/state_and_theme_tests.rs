//! Headless unit tests for `ram-app` theme tokens, state/view-model logic,
//! idle auto-lock, secret redaction, and tracing setup.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::Color32;
use ram_app::logging::{DEFAULT_LOG_FILTER, init_tracing, redact_cookie_like};
use ram_app::state::{
    AccountFilter, AppState, EditAccountForm, GroupFilter, IdleTracker, ImportForm, ImportMode,
    RestoreBackupForm, RowDensity, SettingsForm, SortColumn, SortDirection, UnlockForm, VaultStage,
    normalize_cookie, parse_bulk_cookies, parse_tags, validate_new_password,
};
use ram_app::theme::{
    ITEM_SPACING_X, ITEM_SPACING_Y, ROUNDING_CARD, ROUNDING_CONTROL, ThemePalette, build_style,
    build_visuals,
};
use ram_core::{
    AccountGroup, AccountId, AccountRecord, PresenceState, ProtectorMode, SecretString, Tag,
    ThemeId, VaultPayload,
};
use ram_roblox::AuthenticatedUser;

fn sample_account(
    user_id: u64,
    username: &str,
    alias: Option<&str>,
    notes: &str,
    group_id: Option<&str>,
    tags: &[&str],
    presence: PresenceState,
) -> AccountRecord {
    AccountRecord {
        id: AccountId::new(format!("u-{user_id}")),
        user_id,
        username: username.to_owned(),
        display_name: Some(format!("Display{username}")),
        alias: alias.map(str::to_owned),
        notes: notes.to_owned(),
        group_id: group_id.map(str::to_owned),
        tags: tags.iter().copied().filter_map(Tag::new).collect(),
        cookie: SecretString::new(format!("FAKE_COOKIE_{user_id}")),
        presence,
        created_at_unix: 100,
        updated_at_unix: 100,
        last_launched_unix: None,
    }
}

fn unlocked_state() -> (AppState, Instant) {
    let now = Instant::now();
    let mut state = AppState::new(
        PathBuf::from("/tmp/ram-test"),
        PathBuf::from("/tmp/ram-test/vault.ramv1"),
        false,
        "/tmp/ram-test/backups/backup.ramv1".to_owned(),
        now,
    );
    let payload = VaultPayload {
        groups: vec![
            AccountGroup {
                id: "mains".to_owned(),
                name: "Mains".to_owned(),
                color_hex: None,
            },
            AccountGroup {
                id: "alts".to_owned(),
                name: "Alts".to_owned(),
                color_hex: None,
            },
        ],
        accounts: vec![
            sample_account(
                200,
                "Charlie",
                Some("Trader"),
                "holds limiteds",
                Some("mains"),
                &["trade", "verified"],
                PresenceState::Online,
            ),
            sample_account(
                100,
                "Alpha",
                None,
                "primary builder",
                Some("mains"),
                &["dev"],
                PresenceState::InGame {
                    place_id: Some(1818),
                    root_place_id: None,
                    job_id: None,
                    last_location: Some("Classic Crossroads".to_owned()),
                },
            ),
            sample_account(
                300,
                "Bravo",
                Some("Farm"),
                "idle testing",
                None,
                &["trade"],
                PresenceState::Offline,
            ),
        ],
        ..VaultPayload::default()
    };
    state.apply_unlock_success(ProtectorMode::Password, payload, now);
    (state, now)
}

#[test]
fn theme_palettes_match_ui_palette_spec() {
    let slate = ThemePalette::for_theme(ThemeId::DarkSlate);
    assert!(slate.dark_mode);
    assert_eq!(slate.bg_canvas, Color32::from_rgb(0x0E, 0x0E, 0x0E));
    assert_eq!(slate.bg_surface, Color32::from_rgb(0x15, 0x15, 0x15));
    assert_eq!(slate.bg_elevated, Color32::from_rgb(0x1A, 0x1A, 0x1A));
    assert_eq!(slate.bg_raised, Color32::from_rgb(0x2E, 0x2E, 0x2E));
    assert_eq!(slate.text_note, Color32::from_rgb(0xD6, 0xBB, 0x7D));
    assert_eq!(slate.accent, Color32::from_rgb(0x00, 0x78, 0xD7));
    assert_eq!(slate.selection_border_width, 1.0);

    let light = ThemePalette::for_theme(ThemeId::Light);
    assert!(!light.dark_mode);
    assert_eq!(light.bg_canvas, Color32::from_rgb(0xF4, 0xF6, 0xF9));
    assert_eq!(light.bg_surface, Color32::from_rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(light.text_primary, Color32::from_rgb(0x0F, 0x17, 0x2A));
    assert_eq!(light.accent, Color32::from_rgb(0x02, 0x84, 0xC7));

    let midnight = ThemePalette::for_theme(ThemeId::Midnight);
    assert!(midnight.dark_mode);
    assert_eq!(midnight.bg_canvas, Color32::from_rgb(0x0B, 0x0F, 0x1A));
    assert_eq!(midnight.text_primary, Color32::from_rgb(0xE6, 0xED, 0xF7));
    assert_eq!(midnight.accent, Color32::from_rgb(0x4C, 0x8D, 0xFF));
    assert_eq!(midnight.selection_border_width, 1.5);
}

#[test]
fn build_visuals_and_style_apply_tokens() {
    for theme in [ThemeId::DarkSlate, ThemeId::Light, ThemeId::Midnight] {
        let p = ThemePalette::for_theme(theme);
        let visuals = build_visuals(theme);
        assert_eq!(visuals.dark_mode, p.dark_mode);
        assert_eq!(visuals.panel_fill, p.bg_canvas);
        assert_eq!(visuals.window_fill, p.bg_surface);
        assert!(visuals.table.striped);
        assert_eq!(visuals.table.stripe_fill, Some(p.bg_elevated));
        assert_eq!(
            visuals.window_corner_radius,
            egui::CornerRadius::same(ROUNDING_CARD)
        );
        assert_eq!(
            visuals.widgets.inactive.corner_radius,
            egui::CornerRadius::same(ROUNDING_CONTROL)
        );
        assert_eq!(visuals.selection.stroke.width, p.selection_border_width);

        let style = build_style(theme);
        assert_eq!(style.spacing.item_spacing.x, ITEM_SPACING_X);
        assert_eq!(style.spacing.item_spacing.y, ITEM_SPACING_Y);
    }
}

#[test]
fn filter_search_groups_tags_and_sorting() {
    let (mut state, _) = unlocked_state();

    // Default sort: Username ascending (Alpha, Bravo, Charlie)
    let visible = state.visible_account_indices();
    let names: Vec<&str> = visible
        .iter()
        .map(|&i| {
            state.payload.as_ref().unwrap().accounts[i]
                .username
                .as_str()
        })
        .collect();
    assert_eq!(names, vec!["Alpha", "Bravo", "Charlie"]);

    // Search by notes
    state.filter.search = "limiteds".to_owned();
    assert_eq!(state.visible_account_indices(), vec![0]);

    // Search by user_id
    state.filter.search = "300".to_owned();
    assert_eq!(state.visible_account_indices(), vec![2]);

    // Search by group name
    state.filter.search = "mains".to_owned();
    assert_eq!(state.visible_account_indices().len(), 2);

    // Group chip filter
    state.filter.clear_filters();
    state.filter.group = GroupFilter::Ungrouped;
    assert_eq!(state.visible_account_indices(), vec![2]);

    state.filter.group = GroupFilter::Group("mains".to_owned());
    assert_eq!(state.visible_account_indices().len(), 2);

    // Tag filter (AND semantics)
    state.filter.clear_filters();
    state.filter.toggle_tag(Tag::new("trade").unwrap());
    assert_eq!(state.visible_account_indices().len(), 2);
    state.filter.toggle_tag(Tag::new("verified").unwrap());
    assert_eq!(state.visible_account_indices(), vec![0]);

    // Sort by UserId desc
    state.filter.clear_filters();
    state.filter.click_column(SortColumn::UserId);
    assert_eq!(state.filter.sort_dir, SortDirection::Asc);
    state.filter.click_column(SortColumn::UserId);
    assert_eq!(state.filter.sort_dir, SortDirection::Desc);
    let ids: Vec<u64> = state
        .visible_account_indices()
        .iter()
        .map(|&i| state.payload.as_ref().unwrap().accounts[i].user_id)
        .collect();
    assert_eq!(ids, vec![300, 200, 100]);

    // Sort by Status (InGame < Online < Offline)
    let mut status_filter = AccountFilter::default();
    status_filter.click_column(SortColumn::Status);
    let payload = state.payload.as_ref().unwrap();
    let ordered: Vec<&str> = status_filter
        .filter_and_sort(&payload.accounts, &payload.groups)
        .iter()
        .map(|&i| payload.accounts[i].username.as_str())
        .collect();
    assert_eq!(ordered, vec!["Alpha", "Charlie", "Bravo"]);
}

#[test]
fn select_all_visible_respects_active_filter() {
    let (mut state, _) = unlocked_state();
    state.filter.group = GroupFilter::Ungrouped;

    state.toggle_select_all_visible();
    assert_eq!(state.selected.len(), 1);
    assert!(state.selected.contains(&AccountId::new("u-300")));

    // Second toggle clears visible selection
    state.toggle_select_all_visible();
    assert!(state.selected.is_empty());
}

#[test]
fn idle_tracker_and_auto_lock_clear_state() {
    let (mut state, start) = unlocked_state();
    state.payload.as_mut().unwrap().settings.auto_lock_minutes = 5;
    state.import_form.single_cookie = "DO_NOT_KEEP_COOKIE".to_owned();
    state.unlock_form.password = "DO_NOT_KEEP_PW".to_owned();

    let tracker = IdleTracker::new(start);
    assert!(!tracker.is_timed_out(start + Duration::from_secs(299), 5));
    assert!(tracker.is_timed_out(start + Duration::from_secs(300), 5));
    assert!(!tracker.is_timed_out(start + Duration::from_secs(99999), 0));
    assert_eq!(tracker.remaining(start + Duration::from_secs(60), 0), None);

    assert!(!state.check_auto_lock(start + Duration::from_secs(299)));
    assert!(matches!(state.stage, VaultStage::Unlocked { .. }));

    assert!(state.check_auto_lock(start + Duration::from_secs(301)));
    assert_eq!(
        state.stage,
        VaultStage::Locked {
            mode: ProtectorMode::Password
        }
    );
    assert!(state.payload.is_none());
    assert!(state.import_form.single_cookie.is_empty());
    assert!(state.unlock_form.password.is_empty());
    assert!(state.selected.is_empty());
}

#[test]
fn parse_helpers_and_cookie_normalization() {
    assert_eq!(
        parse_tags(" main, trade , main, , alt "),
        vec![
            Tag::new("main").unwrap(),
            Tag::new("trade").unwrap(),
            Tag::new("alt").unwrap()
        ]
    );

    let normalized = normalize_cookie("  .ROBLOSECURITY=SYNTHETIC_TOKEN_VALUE  ").unwrap();
    assert_eq!(normalized.expose_secret(), "SYNTHETIC_TOKEN_VALUE");
    assert!(normalize_cookie("   ").is_none());
    assert!(normalize_cookie("# comment").is_none());

    let bulk = parse_bulk_cookies("# header\n\nTOKEN_ONE\n.ROBLOSECURITY=TOKEN_TWO\n");
    assert_eq!(bulk.len(), 2);
    assert_eq!(bulk[0].0, 3);
    assert_eq!(bulk[0].1.expose_secret(), "TOKEN_ONE");
    assert_eq!(bulk[1].0, 4);
    assert_eq!(bulk[1].1.expose_secret(), "TOKEN_TWO");

    let mut form = ImportForm::default();
    form.mode = ImportMode::Bulk;
    form.bulk_cookies = "# ignore\nA\nB\n".to_owned();
    assert_eq!(form.bulk_candidate_count(), 2);
    form.clear_secrets();
    assert!(form.bulk_cookies.is_empty());
}

#[test]
fn import_edit_group_delete_and_backup_merge() {
    let (mut state, _) = unlocked_state();

    // Import: 1 update existing (200), 1 new (400), 1 rejected (line 3)
    let outcomes = state.apply_import_results(
        vec![
            (
                2,
                AuthenticatedUser {
                    id: 400,
                    name: "Delta".to_owned(),
                    display_name: "DeltaD".to_owned(),
                },
                SecretString::new("NEW_TOKEN_400".to_owned()),
            ),
            (
                1,
                AuthenticatedUser {
                    id: 200,
                    name: "CharlieRenamed".to_owned(),
                    display_name: "CharlieD".to_owned(),
                },
                SecretString::new("UPDATED_TOKEN_200".to_owned()),
            ),
        ],
        vec![(3, "authentication failed (HTTP 401)".to_owned())],
        Some("alts".to_owned()),
        vec![Tag::new("imported").unwrap()],
        None,
        500,
    );
    assert_eq!(outcomes.len(), 3);
    assert_eq!(outcomes[0].index, 1);
    assert!(outcomes[0].result.as_ref().unwrap().updated_existing);
    assert_eq!(outcomes[1].index, 2);
    assert!(!outcomes[1].result.as_ref().unwrap().updated_existing);
    assert_eq!(outcomes[2].index, 3);
    assert!(outcomes[2].result.is_err());
    assert_eq!(state.payload.as_ref().unwrap().accounts.len(), 4);

    // Edit account
    let edit = EditAccountForm {
        id: AccountId::new("u-400"),
        username: "Delta".to_owned(),
        user_id: 400,
        alias: "  Runner ".to_owned(),
        notes: "Updated note".to_owned(),
        group_id: Some("mains".to_owned()),
        tags_input: "fast, test".to_owned(),
    };
    assert!(state.apply_account_edit(&edit, 600));
    let delta = state
        .payload
        .as_ref()
        .unwrap()
        .accounts
        .iter()
        .find(|a| a.user_id == 400)
        .unwrap();
    assert_eq!(delta.alias.as_deref(), Some("Runner"));
    assert_eq!(delta.notes, "Updated note");
    assert_eq!(delta.group_id.as_deref(), Some("mains"));

    // Create group validation
    assert!(state.create_group("   ").is_err());
    assert!(state.create_group("mains").is_err());
    let g = state.create_group("VIP Squad").unwrap();
    assert_eq!(g.id, "vip-squad");

    // Delete account
    state.selected.insert(AccountId::new("u-400"));
    assert_eq!(state.delete_accounts(&[AccountId::new("u-400")]), 1);
    assert!(!state.selected.contains(&AccountId::new("u-400")));
    assert_eq!(state.payload.as_ref().unwrap().accounts.len(), 3);

    // Merge backup
    let incoming = VaultPayload {
        groups: vec![AccountGroup {
            id: "backup-grp".to_owned(),
            name: "Backup".to_owned(),
            color_hex: None,
        }],
        accounts: vec![
            sample_account(
                200,
                "CharlieBackup",
                None,
                "",
                None,
                &["from-backup"],
                PresenceState::Offline,
            ),
            sample_account(
                500,
                "Echo",
                None,
                "restored",
                Some("backup-grp"),
                &[],
                PresenceState::Offline,
            ),
        ],
        ..VaultPayload::default()
    };
    let (added, updated) = state.merge_backup_payload(incoming);
    assert_eq!((added, updated), (1, 1));
    assert_eq!(state.payload.as_ref().unwrap().accounts.len(), 4);

    // Replace backup
    let replace_payload = VaultPayload {
        accounts: vec![sample_account(
            999,
            "OnlyOne",
            None,
            "",
            None,
            &[],
            PresenceState::Online,
        )],
        ..VaultPayload::default()
    };
    state.replace_backup_payload(replace_payload);
    assert_eq!(state.payload.as_ref().unwrap().accounts.len(), 1);
}

#[test]
fn password_validation_and_secret_debug_redaction() {
    assert!(validate_new_password("", "").is_err());
    assert!(validate_new_password("short", "short").is_err());
    assert!(validate_new_password("longpassword", "mismatch").is_err());
    assert!(validate_new_password("longpassword", "longpassword").is_ok());

    let mut unlock = UnlockForm::new(false);
    unlock.password = "SUPER_SECRET_PW".to_owned();
    unlock.confirm_password = "SUPER_SECRET_PW".to_owned();
    let dbg_unlock = format!("{unlock:?}");
    assert!(!dbg_unlock.contains("SUPER_SECRET_PW"));
    assert!(dbg_unlock.contains("[REDACTED]"));

    let mut import = ImportForm::default();
    import.single_cookie = "SECRET_COOKIE_1".to_owned();
    import.bulk_cookies = "SECRET_COOKIE_2".to_owned();
    let dbg_import = format!("{import:?}");
    assert!(!dbg_import.contains("SECRET_COOKIE_1"));
    assert!(!dbg_import.contains("SECRET_COOKIE_2"));
    assert!(dbg_import.contains("[REDACTED]"));

    let mut settings = SettingsForm::new("/tmp/out.ramv1".to_owned());
    settings.new_password = "SECRET_NEW_PW".to_owned();
    settings.backup_export_password = "SECRET_BACKUP_PW".to_owned();
    settings.backup_import_password = "SECRET_IMPORT_PW".to_owned();
    let dbg_settings = format!("{settings:?}");
    assert!(!dbg_settings.contains("SECRET_NEW_PW"));
    assert!(!dbg_settings.contains("SECRET_BACKUP_PW"));
    assert!(!dbg_settings.contains("SECRET_IMPORT_PW"));

    let mut restore = RestoreBackupForm::new(false);
    restore.backup_password = "SECRET_RESTORE_BPW".to_owned();
    restore.vault_password = "SECRET_RESTORE_VPW".to_owned();
    let dbg_restore = format!("{restore:?}");
    assert!(!dbg_restore.contains("SECRET_RESTORE_BPW"));
    assert!(!dbg_restore.contains("SECRET_RESTORE_VPW"));
}

#[test]
fn density_and_logging_redaction() {
    assert_eq!(RowDensity::Compact.row_height(), 28.0);
    assert_eq!(RowDensity::Comfortable.row_height(), 34.0);
    assert_eq!(RowDensity::Compact.toggle(), RowDensity::Comfortable);

    init_tracing();
    init_tracing(); // idempotent
    assert!(DEFAULT_LOG_FILTER.contains("reqwest=warn"));
    assert!(DEFAULT_LOG_FILTER.contains("hyper=warn"));

    assert_eq!(
        redact_cookie_like("_|WARNING:-DO-NOT-SHARE-THIS.--abc"),
        "[REDACTED]"
    );
    assert_eq!(redact_cookie_like(".ROBLOSECURITY=abcdef"), "[REDACTED]");
    assert_eq!(redact_cookie_like("normal error"), "normal error");
}

#[test]
fn launch_form_validates_targets_and_redacts_private_links() {
    use ram_app::state::{LaunchForm, LaunchMode};
    use ram_core::LaunchTarget;

    let mut form = LaunchForm::default();
    assert!(form.build_target().is_err());

    form.place_id_input = "2753915549".to_owned();
    assert_eq!(
        form.build_target().unwrap(),
        LaunchTarget::PlaceId {
            place_id: 2753915549
        }
    );

    form.job_id_input = "abc-123-def".to_owned();
    assert_eq!(
        form.build_target().unwrap(),
        LaunchTarget::PlaceJob {
            place_id: 2753915549,
            job_id: "abc-123-def".to_owned()
        }
    );

    form.job_id_input = "bad job id".to_owned();
    assert!(form.build_target().is_err());

    form.mode = LaunchMode::PrivateServerLink;
    form.private_link_input =
        "https://www.roblox.com/games/1818/Crossroads?privateServerLinkCode=SECRET_LINK_999"
            .to_owned();
    let dbg = format!("{form:?}");
    assert!(!dbg.contains("SECRET_LINK_999"));
    assert!(matches!(
        form.build_target().unwrap(),
        LaunchTarget::PrivateServerLink { place_id: 1818, .. }
    ));

    form.clear_sensitive();
    assert!(form.private_link_input.is_empty());

    form.private_link_input =
        "https://evil.example/games/1818?privateServerLinkCode=nope".to_owned();
    assert!(form.build_target().is_err());
}

#[test]
fn avatar_headshot_cache_is_bounded_and_evicts_oldest() {
    use ram_app::state::{AvatarHeadshotCache, CachedAvatarHeadshot};

    let mut cache = AvatarHeadshotCache::with_capacity(2);
    let make = |id: u64| CachedAvatarHeadshot {
        user_id: id,
        state: "Completed".to_owned(),
        image_url: Some(format!("https://tr.rbxcdn.com/{id}.png")),
        fetched_at_unix: 100,
    };

    assert!(!cache.insert(make(1)));
    assert!(!cache.insert(make(2)));
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.missing_user_ids(&[1, 2, 3, 3]), vec![3]);

    // Refreshing key 1 moves it to the back so key 2 is evicted next.
    assert!(!cache.insert(make(1)));
    assert!(cache.insert(make(3)));
    assert_eq!(cache.len(), 2);
    assert!(cache.peek(1).is_some());
    assert!(cache.peek(2).is_none());
    assert!(cache.peek(3).is_some());

    cache.clear();
    assert!(cache.is_empty());
}

#[test]
fn presence_status_tracks_rate_limit_and_auto_poll() {
    use ram_app::state::PresenceStatus;

    let start = Instant::now();
    let mut status = PresenceStatus::default();
    status.schedule_next_poll(start, 60);
    assert!(!status.is_auto_poll_due(start + Duration::from_secs(30), 60));
    assert!(status.is_auto_poll_due(start + Duration::from_secs(60), 60));

    status.apply_rate_limit(start, 5_000);
    assert!(status.is_rate_limited(start));
    assert_eq!(status.remaining_rate_limit_secs(start), 5);
    assert!(!status.is_auto_poll_due(start + Duration::from_secs(3), 60));
    assert!(status.is_auto_poll_due(start + Duration::from_secs(6), 60));

    status.clear_rate_limit();
    assert!(!status.is_rate_limited(start));
}

#[test]
fn tiling_state_and_apply_launch_results_behave_cleanly() {
    use ram_app::state::{LaunchOutcome, MonitorTarget, TilingState};

    let mut tiling = TilingState::default();
    assert_eq!(tiling.resolve_monitor_point().unwrap(), (0, 0));
    tiling.monitor_target = MonitorTarget::CustomPoint;
    tiling.custom_x_input = "-1280".to_owned();
    tiling.custom_y_input = "200".to_owned();
    assert_eq!(tiling.resolve_monitor_point().unwrap(), (-1280, 200));
    tiling.custom_x_input = "not-a-number".to_owned();
    assert!(tiling.resolve_monitor_point().is_err());

    let (mut state, now) = unlocked_state();
    state.selected.insert(AccountId::new("u-100"));
    state.selected.insert(AccountId::new("u-200"));
    assert_eq!(state.selected_launch_refs().len(), 2);

    let (ok, err) = state.apply_launch_results(
        vec![
            LaunchOutcome {
                account_id: AccountId::new("u-100"),
                user_id: 100,
                username: "Alpha".to_owned(),
                result: Ok(()),
            },
            LaunchOutcome {
                account_id: AccountId::new("u-200"),
                user_id: 200,
                username: "Charlie".to_owned(),
                result: Err("ticket failed".to_owned()),
            },
        ],
        9999,
    );
    assert_eq!((ok, err), (1, 1));
    assert!(state.dirty);
    assert_eq!(
        state
            .payload
            .as_ref()
            .unwrap()
            .accounts
            .iter()
            .find(|a| a.user_id == 100)
            .unwrap()
            .last_launched_unix,
        Some(9999)
    );

    // Presence update clears stale cookies cleanly on lock.
    let updated = state.apply_presence_results(
        vec![ram_roblox::UserPresence {
            user_id: 300,
            presence: PresenceState::Online,
            universe_id: None,
            place_id: None,
            root_place_id: None,
            game_id: None,
            last_location: None,
        }],
        Vec::new(),
        None,
        None,
        10_000,
        now,
    );
    assert_eq!(updated, 1);

    state.lock();
    assert!(state.avatar_cache.is_empty());
    assert!(state.launch_form.targets.is_empty());
}

#[test]
fn nineteen_token_presets_derived_math_and_translucent_mode() {
    use ram_app::theme::{
        BUILTIN_PRESETS, ColorRole, ThemeLibrary, ThemePalette, color_to_hex, compute_accent_text,
        compute_on_accent, contrast_ratio, ease_out_cubic, mix, parse_hex_color,
    };

    assert_eq!(BUILTIN_PRESETS.len(), 8);

    // Verify Default preset explicit derived overrides
    let default_def = BUILTIN_PRESETS[0].to_definition();
    let p = ThemePalette::from_definition(&default_def, ThemeId::DarkSlate);
    assert_eq!(color_to_hex(p.bg), "#0E0E0E");
    assert_eq!(color_to_hex(p.panel), "#151515");
    assert_eq!(color_to_hex(p.input), "#1A1A1A");
    assert_eq!(color_to_hex(p.text), "#EDEDED");
    assert_eq!(color_to_hex(p.muted), "#AAAAAA");
    assert_eq!(color_to_hex(p.line), "#242424");
    assert_eq!(color_to_hex(p.select), "#2A2A2A");
    assert_eq!(color_to_hex(p.note), "#D6BB7D");
    assert_eq!(color_to_hex(p.accent), "#0078D7");
    assert_eq!(color_to_hex(p.hover), "#3A3A3A");
    assert_eq!(color_to_hex(p.pressed), "#1E1E1E");
    assert_eq!(color_to_hex(p.raised), "#2E2E2E");
    assert_eq!(color_to_hex(p.accent_hover), "#1A8FE0");
    assert_eq!(color_to_hex(p.accent_pressed), "#006DC4");
    assert_eq!(color_to_hex(p.accent_bright), "#3A7BD5");
    assert_eq!(color_to_hex(p.accent_soft), "#3A5A9A");
    assert_eq!(color_to_hex(p.accent_text), "#5DBBFF");
    assert_eq!(color_to_hex(p.accent_deep), "#0A1A2A");
    assert_eq!(color_to_hex(p.on_accent_token), "#FFFFFF");

    // Verify every non-Default preset guarantees ACCENT_TEXT >= 4.5:1 on BG (or max mix)
    for preset in &BUILTIN_PRESETS[1..] {
        let def = preset.to_definition();
        let pal = ThemePalette::from_definition(&def, ThemeId::DarkSlate);
        let c = contrast_ratio(pal.accent_text, pal.bg);
        assert!(c >= 4.5, "preset {} contrast {c:.2} < 4.5", preset.name);
        let _ = compute_accent_text(pal.accent, pal.bg);
        let on = compute_on_accent(pal.accent);
        assert!(on == Color32::WHITE || on == Color32::from_rgb(0x10, 0x10, 0x10));
    }

    // Translucent mode alphas + opaque menu invariants
    let mut trans_def = default_def.clone();
    trans_def.translucent_surfaces = true;
    let tp = ThemePalette::from_definition(&trans_def, ThemeId::DarkSlate);
    assert_eq!(tp.bg.a(), 60);
    assert_eq!(tp.panel.a(), 160);
    assert_eq!(tp.input.a(), 180);
    assert_eq!(tp.raised.a(), 185);
    assert_eq!(tp.select.a(), 215);
    assert_eq!(tp.hover.a(), 225);
    assert_eq!(tp.pressed.a(), 225);
    assert_eq!(tp.opaque_panel.a(), 255);
    assert_eq!(tp.opaque_select.a(), 255);

    // Basic helpers
    assert_eq!(
        mix(Color32::BLACK, Color32::WHITE, 0.5),
        Color32::from_rgb(128, 128, 128)
    );
    assert_eq!(
        parse_hex_color("#0078d7"),
        Some(Color32::from_rgb(0x00, 0x78, 0xD7))
    );
    assert!(parse_hex_color("bad").is_none());
    assert!((contrast_ratio(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 0.01);
    assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-5);
    assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-5);

    // ThemeLibrary CRUD & built-in guards
    let mut lib = ThemeLibrary::default();
    assert!(lib.upsert_custom(default_def.clone()).is_err());
    assert!(lib.delete_custom("Default").is_err());
    assert!(lib.rename_custom("Default", "Nope").is_err());

    let mut custom = default_def;
    custom.name = "My Custom".to_owned();
    custom.base.accent = "#FF5500".to_owned();
    lib.upsert_custom(custom).unwrap();
    lib.active_theme_name = "My Custom".to_owned();
    assert_eq!(lib.active_definition().base.accent, "#FF5500");

    lib.rename_custom("My Custom", "Renamed").unwrap();
    assert_eq!(lib.active_theme_name, "Renamed");
    lib.delete_custom("Renamed").unwrap();
    assert_eq!(lib.active_theme_name, "Default");

    // ThemeEditorState dirty / reset tracking
    let mut ed =
        ram_app::state::ThemeEditorState::from_definition(BUILTIN_PRESETS[3].to_definition());
    assert!(!ed.dirty);
    ed.set_role_hex(ColorRole::Accent, "#123456".to_owned());
    assert!(ed.dirty);
    assert_eq!(ed.draft.base.accent, "#123456");
    ed.reset_role(ColorRole::Accent);
    assert_eq!(ed.draft.base.accent, BUILTIN_PRESETS[3].accent);
}

#[test]
fn ui_prefs_nav_hide_show_and_reorder_math() {
    use ram_app::ui_prefs::{NavTabId, UiPreferences, move_item_to_slot, move_selected_indices};

    let mut prefs = UiPreferences::default();
    prefs.hide_tab(NavTabId::Console);
    assert!(prefs.is_tab_hidden(NavTabId::Console));
    // Accounts & Settings can never be hidden
    prefs.hide_tab(NavTabId::Accounts);
    prefs.hide_tab(NavTabId::Settings);
    assert!(!prefs.is_tab_hidden(NavTabId::Accounts));
    assert!(!prefs.is_tab_hidden(NavTabId::Settings));
    prefs.show_tab(NavTabId::Console);
    assert!(!prefs.is_tab_hidden(NavTabId::Console));

    let mut items = vec!['a', 'b', 'c', 'd'];
    assert!(move_item_to_slot(&mut items, 0, 3));
    assert_eq!(items, vec!['b', 'c', 'a', 'd']);

    let mut block = vec!['a', 'b', 'c', 'd', 'e'];
    assert!(move_selected_indices(&mut block, &[0, 2], 5));
    assert_eq!(block, vec!['b', 'd', 'e', 'a', 'c']);

    let (mut state, _) = unlocked_state();
    let moved = state.reorder_accounts_to_slot(&[AccountId::new("u-300")], 0);
    assert!(moved);
    assert!(state.manual_order);
    let visible = state.visible_account_indices();
    assert_eq!(
        state.payload.as_ref().unwrap().accounts[visible[0]].user_id,
        300
    );
}
