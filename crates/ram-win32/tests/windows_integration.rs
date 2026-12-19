//! Native Windows integration tests executed on `windows-latest` CI.

#![cfg(windows)]

use ram_core::{KeyProtector, KeyProtectorError, SecretString};
use ram_win32::{
    DpapiKeyProtector, MultiInstanceGuard, MutexAcquireResult, PlatformError, launch_roblox_uri,
    primary_monitor_info,
};

#[test]
fn dpapi_wrap_and_unwrap_roundtrip_and_aad_binding() {
    let protector = DpapiKeyProtector::new();
    let dek = [0xA5u8; 32];
    let aad = b"RAMV1-test-header";

    let wrapped = protector.wrap_dek(&dek, aad).expect("DPAPI wrap succeeds");
    assert_ne!(wrapped.as_slice(), &dek);

    let recovered = protector
        .unwrap_dek(&wrapped, aad)
        .expect("DPAPI unwrap succeeds with matching AAD");
    assert_eq!(*recovered, dek);

    // Mismatched AAD / entropy must fail decryption.
    let err = protector
        .unwrap_dek(&wrapped, b"RAMV1-wrong-header")
        .expect_err("mismatched AAD must fail");
    assert!(matches!(err, KeyProtectorError::Failed(_)));
}

#[test]
fn multi_instance_guard_acquire_conflict_and_reacquire_after_drop() {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let mutex_name = format!("Local\\RAM_TestMutex_{pid}_{nanos}");

    let first = MultiInstanceGuard::acquire_named(&mutex_name).expect("first acquire succeeds");
    let guard = match first {
        MutexAcquireResult::Acquired(g) => g,
        MutexAcquireResult::AlreadyHeld => panic!("expected fresh test mutex to be acquired"),
    };
    assert_eq!(guard.name(), mutex_name);

    // A second acquire while held must report AlreadyHeld rather than failing or taking ownership.
    let second = MultiInstanceGuard::acquire_named(&mutex_name).expect("second check succeeds");
    assert!(matches!(second, MutexAcquireResult::AlreadyHeld));

    // Dropping the first guard releases and closes the handle so a subsequent acquire succeeds.
    drop(guard);

    let third = MultiInstanceGuard::acquire_named(&mutex_name).expect("reacquire succeeds");
    assert!(matches!(third, MutexAcquireResult::Acquired(_)));
}

#[test]
fn launch_rejects_disallowed_schemes_before_shell_execute() {
    let bad_schemes = [
        "https://example.com",
        "file:///C:/Windows/System32/cmd.exe",
        "javascript:alert(1)",
        "",
        "roblox-player:",
    ];
    for uri in bad_schemes {
        let err = launch_roblox_uri(&SecretString::from(uri)).expect_err("must reject bad scheme");
        assert!(matches!(err, PlatformError::InvalidLaunchUri { .. }));
    }
}

#[test]
fn primary_monitor_work_area_is_valid() {
    let info = primary_monitor_info().expect("primary monitor lookup succeeds");
    assert!(info.monitor_area.is_valid());
    assert!(info.work_area.is_valid());
    assert!(info.is_primary);
}
