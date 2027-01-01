#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use std::sync::atomic::Ordering;

use mypikpak_core::settings::StoredPreferenceValue;
use mypikpak_domain::settings::{PreferenceKey, PreferenceValue, SettingsApplyStatus};
use settings_common::{SettingsFixture, with_timeout};

fn cli_entry(snap: &mypikpak_domain::settings::SettingsSnapshot) -> Option<PreferenceValue> {
    snap.entries
        .iter()
        .find(|entry| entry.key == PreferenceKey::CliEnabled)
        .map(|entry| entry.value.clone())
}

#[tokio::test]
async fn cli_r2_the_switch_is_off_at_first() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    assert_eq!(f.store.get_stored(PreferenceKey::CliEnabled), None);
    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert_eq!(cli_entry(&snap), Some(PreferenceValue::Bool(false)));
    assert!(!f.cli_switch.is_enabled());
}

#[tokio::test]
async fn cli_r2_a_failed_switch_goes_back() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    f.cli_switch.fail.store(true, Ordering::Relaxed);
    let denied = with_timeout(f.service.update(
        &sid,
        PreferenceKey::CliEnabled,
        PreferenceValue::Bool(true),
    ))
    .await
    .unwrap();
    assert_eq!(denied, SettingsApplyStatus::OsDenied);
    assert_eq!(f.store.get_stored(PreferenceKey::CliEnabled), None);
    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert_eq!(cli_entry(&snap), Some(PreferenceValue::Bool(false)));
    assert!(!f.cli_switch.is_enabled());

    f.cli_switch.fail.store(false, Ordering::Relaxed);
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::CliEnabled,
            PreferenceValue::Bool(true),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert!(f.cli_switch.is_enabled());
    assert_eq!(
        f.store.get_stored(PreferenceKey::CliEnabled),
        Some(StoredPreferenceValue::Bool(true))
    );

    f.cli_switch.fail.store(true, Ordering::Relaxed);
    let denied_off = with_timeout(f.service.update(
        &sid,
        PreferenceKey::CliEnabled,
        PreferenceValue::Bool(false),
    ))
    .await
    .unwrap();
    assert_eq!(denied_off, SettingsApplyStatus::OsDenied);
    assert_eq!(
        f.store.get_stored(PreferenceKey::CliEnabled),
        Some(StoredPreferenceValue::Bool(true))
    );
    assert!(f.cli_switch.is_enabled());
}

#[tokio::test]
async fn cli_r2_a_switch_that_fails_half_way_is_put_back() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // Only the first call fails; the restore call succeeds and puts false back.
    f.cli_switch.fail_once.store(true, Ordering::Relaxed);
    let denied = with_timeout(f.service.update(
        &sid,
        PreferenceKey::CliEnabled,
        PreferenceValue::Bool(true),
    ))
    .await
    .unwrap();
    assert_eq!(denied, SettingsApplyStatus::OsDenied);
    assert_eq!(*f.cli_switch.calls.lock().unwrap(), vec![true, false]);
    assert_eq!(f.store.get_stored(PreferenceKey::CliEnabled), None);
    assert!(!f.cli_switch.is_enabled());

    // Turn on cleanly, then fail only the first call when turning off.
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::CliEnabled,
            PreferenceValue::Bool(true),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    f.cli_switch.calls.lock().unwrap().clear();
    f.cli_switch.fail_once.store(true, Ordering::Relaxed);
    let denied_off = with_timeout(f.service.update(
        &sid,
        PreferenceKey::CliEnabled,
        PreferenceValue::Bool(false),
    ))
    .await
    .unwrap();
    assert_eq!(denied_off, SettingsApplyStatus::OsDenied);
    assert_eq!(*f.cli_switch.calls.lock().unwrap(), vec![false, true]);
    assert_eq!(
        f.store.get_stored(PreferenceKey::CliEnabled),
        Some(StoredPreferenceValue::Bool(true))
    );
    assert!(f.cli_switch.is_enabled());
}

#[tokio::test]
async fn cli_r2_an_unreadable_preference_repairs_nothing() {
    let f = SettingsFixture::new(false);

    // Missing row is readable and defaults to false.
    assert_eq!(with_timeout(f.service.cli_enabled()).await, Ok(false));

    // Stored true is returned as Ok(true).
    f.store.entries.lock().unwrap().insert(
        ("device".to_owned(), PreferenceKey::CliEnabled),
        mypikpak_core::settings::StoredPreference {
            value: StoredPreferenceValue::Bool(true),
            version: 1,
            updated_at_ms: 1_000,
        },
    );
    assert_eq!(with_timeout(f.service.cli_enabled()).await, Ok(true));

    // Unreadable database returns Err rather than false.
    f.store.fail_load.store(true, Ordering::Relaxed);
    assert!(with_timeout(f.service.cli_enabled()).await.is_err());

    // Corrupted cliEnabled row returns Err rather than false.
    f.store.fail_load.store(false, Ordering::Relaxed);
    f.store.entries.lock().unwrap().clear();
    f.store
        .corrupted
        .lock()
        .unwrap()
        .push(PreferenceKey::CliEnabled);
    assert!(with_timeout(f.service.cli_enabled()).await.is_err());

    // Startup repair runs only when cli_enabled() returns Ok.
    let setup_rs = include_str!("../../desktop/src/wiring/setup.rs");
    let repair_pos = setup_rs
        .find("setup.cli_switch_repair")
        .expect("setup.cli_switch_repair task");
    let repair_end = setup_rs[repair_pos..]
        .find("crate::platform::cli_switch::repair")
        .expect("cli_switch::repair call");
    let repair_header = &setup_rs[repair_pos..repair_pos + repair_end];
    assert!(
        repair_header.contains("if let Ok(enabled) = cli_repair_settings.cli_enabled().await"),
        "repair must run only on Ok(enabled)"
    );
}
