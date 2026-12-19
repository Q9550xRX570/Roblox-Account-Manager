use ram_core::{
    AccountGroup, AccountId, AccountRecord, AppSettings, CRATE_NAME, LaunchTarget, PresenceState,
    ProtectorMode, Rect, SecretString, Tag, ThemeId, TileLayout, VAULT_SCHEMA_VERSION,
    VaultPayload, compute_tile_rects,
};

const SENTINEL_COOKIE: &str = "_|WARNING:-DO-NOT-SHARE-THIS.--FAKE-TEST-COOKIE-123456";

#[test]
fn crate_name_preserved() {
    assert_eq!(CRATE_NAME, "ram-core");
}

#[test]
fn secret_string_is_always_redacted() {
    let mut secret = SecretString::from(SENTINEL_COOKIE);
    assert_eq!(format!("{secret:?}"), "[REDACTED]");
    assert_eq!(format!("{secret}"), "[REDACTED]");
    assert_eq!(secret.expose_secret(), SENTINEL_COOKIE);
    assert_eq!(secret.len(), SENTINEL_COOKIE.len());
    assert!(!secret.is_empty());

    secret.clear();
    assert!(secret.is_empty());
    assert_eq!(secret.expose_secret(), "");
}

#[test]
fn account_record_debug_and_vault_debug_redact_cookie() {
    let record = AccountRecord {
        id: AccountId::new("acct-1"),
        user_id: 42,
        username: "test_user".to_owned(),
        display_name: Some("Test User".to_owned()),
        alias: Some("Main".to_owned()),
        notes: "note".to_owned(),
        group_id: Some("grp-1".to_owned()),
        tags: vec![Tag::new("main").unwrap(), Tag::new("  alt  ").unwrap()],
        cookie: SecretString::from(SENTINEL_COOKIE),
        presence: PresenceState::InGame {
            place_id: Some(123),
            root_place_id: Some(123),
            job_id: Some("job-abc".to_owned()),
            last_location: Some("Test Place".to_owned()),
        },
        created_at_unix: 100,
        updated_at_unix: 200,
        last_launched_unix: Some(150),
    };

    let payload = VaultPayload {
        schema_version: VAULT_SCHEMA_VERSION,
        accounts: vec![record.clone()],
        groups: vec![AccountGroup {
            id: "grp-1".to_owned(),
            name: "Primary".to_owned(),
            color_hex: Some("#3b82f6".to_owned()),
        }],
        settings: AppSettings {
            theme: ThemeId::Midnight,
            multi_instance_enabled: true,
            auto_lock_minutes: 30,
            default_tile_layout: TileLayout::Horizontal,
            tile_gap_px: 8,
            presence_poll_seconds: 45,
        },
    };

    let dbg_record = format!("{record:?}");
    let dbg_payload = format!("{payload:?}");
    assert!(!dbg_record.contains(SENTINEL_COOKIE));
    assert!(!dbg_payload.contains(SENTINEL_COOKIE));
    assert!(dbg_record.contains("[REDACTED]"));
    assert_eq!(record.tags[1].as_str(), "alt");

    // Roundtrip serde through JSON (used inside encrypted RAMV1 envelope).
    let json = serde_json::to_vec(&payload).expect("serialize");
    let decoded: VaultPayload = serde_json::from_slice(&json).expect("deserialize");
    assert_eq!(decoded.schema_version, VAULT_SCHEMA_VERSION);
    assert_eq!(decoded.accounts.len(), 1);
    assert_eq!(decoded.accounts[0].cookie.expose_secret(), SENTINEL_COOKIE);
    assert_eq!(decoded.groups[0].name, "Primary");
    assert_eq!(decoded.settings.theme, ThemeId::Midnight);
    assert_eq!(decoded.settings.default_tile_layout, TileLayout::Horizontal);
}

#[test]
fn tag_and_launch_target_and_protector_mode() {
    assert!(Tag::new("").is_none());
    assert!(Tag::new("   \t\n ").is_none());
    assert_eq!(Tag::new(" farmer ").unwrap().to_string(), "farmer");

    let targets = vec![
        LaunchTarget::PlaceId { place_id: 1818 },
        LaunchTarget::PlaceJob {
            place_id: 1818,
            job_id: "00000000-0000-0000-0000-000000000001".to_owned(),
        },
        LaunchTarget::PrivateServerLink {
            place_id: 1818,
            link_code: "987654321".to_owned(),
            access_code: Some("access-xyz".to_owned()),
        },
    ];
    let encoded = serde_json::to_string(&targets).unwrap();
    let decoded: Vec<LaunchTarget> = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, targets);

    assert_eq!(ProtectorMode::from_u8(1), Some(ProtectorMode::Dpapi));
    assert_eq!(ProtectorMode::from_u8(2), Some(ProtectorMode::Password));
    assert_eq!(ProtectorMode::from_u8(0), None);
    assert_eq!(ProtectorMode::from_u8(99), None);
    assert_eq!(ProtectorMode::Dpapi.as_u8(), 1);
    assert_eq!(ProtectorMode::Password.as_u8(), 2);
}

#[test]
fn tile_rects_edge_cases() {
    let area = Rect::new(0, 0, 1920, 1040);
    assert!(compute_tile_rects(area, 0, TileLayout::Grid, 4).is_empty());
    assert!(compute_tile_rects(Rect::new(0, 0, 0, 100), 2, TileLayout::Grid, 0).is_empty());
    assert!(compute_tile_rects(Rect::new(0, 0, 100, -5), 2, TileLayout::Grid, 0).is_empty());

    for layout in [
        TileLayout::Grid,
        TileLayout::Horizontal,
        TileLayout::Vertical,
        TileLayout::Cascade,
    ] {
        assert_eq!(compute_tile_rects(area, 1, layout, 12), vec![area]);
    }
}

#[test]
fn tile_rects_grid_horizontal_vertical_bounds_and_exact_coverage() {
    // Non-zero secondary monitor origin (e.g., right of primary monitor, slightly shifted up).
    let area = Rect::new(1920, -120, 1921, 1041);

    // Zero gap: Horizontal spans exact width and full height.
    let h = compute_tile_rects(area, 3, TileLayout::Horizontal, -10);
    assert_eq!(h.len(), 3);
    assert_eq!(h[0].x, area.x);
    assert_eq!(h[2].right(), area.right());
    for (i, rect) in h.iter().enumerate() {
        assert!(area.contains_rect(*rect), "horizontal[{i}] out of bounds");
        assert_eq!(rect.y, area.y);
        assert_eq!(rect.height, area.height);
        if i > 0 {
            assert_eq!(rect.x, h[i - 1].right());
        }
    }

    // Gap 8: Vertical stacks with exact 8px spacing.
    let v = compute_tile_rects(area, 4, TileLayout::Vertical, 8);
    assert_eq!(v.len(), 4);
    assert_eq!(v[0].y, area.y);
    assert_eq!(v[3].bottom(), area.bottom());
    for (i, rect) in v.iter().enumerate() {
        assert!(area.contains_rect(*rect), "vertical[{i}] out of bounds");
        assert_eq!(rect.x, area.x);
        assert_eq!(rect.width, area.width);
        if i > 0 {
            assert_eq!(rect.y, v[i - 1].bottom() + 8);
        }
    }

    // Grid for counts 2..=12 stays strictly inside monitor work area and has no overlaps.
    for count in 2..=12 {
        let rects = compute_tile_rects(area, count, TileLayout::Grid, 6);
        assert_eq!(rects.len(), count);
        for (i, a) in rects.iter().enumerate() {
            assert!(area.contains_rect(*a), "grid[{count}][{i}] out of bounds");
            for (j, b) in rects.iter().enumerate().skip(i + 1) {
                let overlaps = a.x < b.right()
                    && a.right() > b.x
                    && a.y < b.bottom()
                    && a.bottom() > b.y;
                assert!(!overlaps, "grid[{count}] rects {i} and {j} overlap");
            }
        }
    }

    // Exact 2x2 grid check with zero gap.
    let g4 = compute_tile_rects(Rect::new(0, 0, 1000, 800), 4, TileLayout::Grid, 0);
    assert_eq!(
        g4,
        vec![
            Rect::new(0, 0, 500, 400),
            Rect::new(500, 0, 500, 400),
            Rect::new(0, 400, 500, 400),
            Rect::new(500, 400, 500, 400),
        ]
    );
}

#[test]
fn tile_rects_cascade_and_excessive_gap_clamping() {
    let area = Rect::new(100, 50, 1280, 720);
    let c = compute_tile_rects(area, 20, TileLayout::Cascade, 16);
    assert_eq!(c.len(), 20);
    for (i, rect) in c.iter().enumerate() {
        assert!(area.contains_rect(*rect), "cascade[{i}] out of bounds");
    }
    assert!(c[1].x > c[0].x && c[1].y > c[0].y);

    // Pathologically huge gap clamps so every window stays >= 1px inside the area.
    let tiny = Rect::new(0, 0, 10, 10);
    let rects = compute_tile_rects(tiny, 5, TileLayout::Horizontal, 9999);
    assert_eq!(rects.len(), 5);
    for r in rects {
        assert!(tiny.contains_rect(r));
        assert!(r.width >= 1);
    }
}
