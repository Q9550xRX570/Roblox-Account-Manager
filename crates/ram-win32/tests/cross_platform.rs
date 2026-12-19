//! Cross-platform unit tests for URI validation, window matching, error mapping, and stubs.

use ram_core::{KeyProtector, KeyProtectorError, ProtectorMode, SecretString};
use ram_win32::{
    DpapiKeyProtector, MultiInstanceGuard, PlatformError, ROBLOX_SINGLETON_MUTEX, is_roblox_window,
    launch_roblox_uri, validate_roblox_launch_uri,
};

#[test]
fn accepts_valid_roblox_player_and_deep_link_uris() {
    let valid = [
        "roblox-player:1+launchmode:play+gameinfo:ticket123+launchtime:1+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2F",
        "ROBLOX-PLAYER:1+launchmode:play",
        "roblox://experiences/start?placeId=12345",
        "ROBLOX://placeId=12345",
    ];

    for uri in valid {
        assert_eq!(
            validate_roblox_launch_uri(uri),
            Ok(()),
            "expected valid: {uri}"
        );
    }
}

#[test]
fn rejects_non_roblox_or_malformed_launch_uris() {
    let invalid = [
        "",
        "   ",
        "roblox-player:",
        "roblox://",
        "http://example.com",
        "https://www.roblox.com/games/12345",
        "javascript:alert(1)",
        "file:///C:/Windows/System32/cmd.exe",
        "cmd://calc",
        "ms-msdt:id",
        "roblox-studio://launch",
        " roblox-player:1+launchmode:play",
        "roblox-player:1+launchmode:play ",
        "roblox-player:1+launchmode:play\r\nfoo",
        "roblox-player:1+launchmode:play\n",
        "roblox-player:1+launchmode:play\t",
        "roblox-player:1+launchmode:play\0injected",
        "ééé",
    ];

    for uri in invalid {
        let err = validate_roblox_launch_uri(uri).expect_err("expected rejection");
        assert!(
            matches!(err, PlatformError::InvalidLaunchUri { .. }),
            "unexpected error for {uri:?}: {err:?}"
        );

        // Ensure launch_roblox_uri also rejects invalid schemes before platform dispatch.
        let secret = SecretString::from(uri);
        let launch_err = launch_roblox_uri(&secret).expect_err("expected launch rejection");
        assert!(matches!(launch_err, PlatformError::InvalidLaunchUri { .. }));
    }
}

#[test]
fn invalid_launch_uri_error_never_leaks_secret_content() {
    let secret_payload = "https://evil.example/?cookie=SUPER_SECRET_TOKEN_XYZ";
    let err = launch_roblox_uri(&SecretString::from(secret_payload)).unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains("SUPER_SECRET_TOKEN_XYZ"));
    assert!(!msg.contains("evil.example"));
}

#[test]
fn error_mapping_to_key_protector_error() {
    assert!(matches!(
        KeyProtectorError::from(PlatformError::UnsupportedOnOs),
        KeyProtectorError::Unavailable
    ));

    let failed = KeyProtectorError::from(PlatformError::DpapiFailed {
        operation: "CryptProtectData",
        code: Some(5),
    });
    match failed {
        KeyProtectorError::Failed(msg) => {
            assert!(msg.contains("CryptProtectData"));
            assert!(msg.contains("5"));
        }
        other => panic!("expected KeyProtectorError::Failed, got {other:?}"),
    }
}

#[test]
fn roblox_window_class_matcher() {
    assert!(is_roblox_window("WINDOWSCLIENT", "Roblox"));
    assert!(is_roblox_window("WINDOWSCLIENT", ""));
    assert!(is_roblox_window("ApplicationFrameWindow", "Roblox"));
    assert!(is_roblox_window("applicationframewindow", "  roblox  "));
    assert!(!is_roblox_window("Chrome_WidgetWin_1", "Roblox"));
    assert!(!is_roblox_window("ApplicationFrameWindow", "Settings"));
    assert!(!is_roblox_window("Notepad", "Roblox.txt"));
}

#[test]
fn mutex_rejects_empty_and_nul_names_everywhere() {
    assert!(matches!(
        MultiInstanceGuard::acquire_named(""),
        Err(PlatformError::MutexFailed { .. })
    ));
    assert!(matches!(
        MultiInstanceGuard::acquire_named("bad\0name"),
        Err(PlatformError::MutexFailed { .. })
    ));
    assert_eq!(ROBLOX_SINGLETON_MUTEX, "ROBLOX_singletonMutex");
}

#[test]
fn dpapi_protector_reports_dpapi_mode() {
    let protector = DpapiKeyProtector::new();
    assert_eq!(protector.mode_id(), ProtectorMode::Dpapi);
}

#[cfg(not(windows))]
#[test]
fn non_windows_stubs_return_unsupported_on_os() {
    use ram_core::{Rect, TileLayout};
    use ram_win32::MonitorInfo;

    let protector = DpapiKeyProtector::new();
    let dek = [0x42u8; 32];
    assert!(matches!(
        protector.wrap_dek(&dek, b"aad"),
        Err(KeyProtectorError::Unavailable)
    ));
    assert!(matches!(
        protector.unwrap_dek(b"cipher", b"aad"),
        Err(KeyProtectorError::Unavailable)
    ));
    assert_eq!(
        MultiInstanceGuard::acquire_roblox_singleton().unwrap_err(),
        PlatformError::UnsupportedOnOs
    );
    assert_eq!(
        ram_win32::enumerate_roblox_windows().unwrap_err(),
        PlatformError::UnsupportedOnOs
    );
    assert_eq!(
        ram_win32::primary_monitor_info().unwrap_err(),
        PlatformError::UnsupportedOnOs
    );
    let monitor = MonitorInfo {
        work_area: Rect::new(0, 0, 1920, 1040),
        monitor_area: Rect::new(0, 0, 1920, 1080),
        is_primary: true,
    };
    assert_eq!(
        ram_win32::tile_roblox_windows(monitor, TileLayout::Grid, 4).unwrap_err(),
        PlatformError::UnsupportedOnOs
    );
    assert_eq!(
        launch_roblox_uri(&SecretString::from("roblox-player:1+launchmode:play")).unwrap_err(),
        PlatformError::UnsupportedOnOs
    );
}
