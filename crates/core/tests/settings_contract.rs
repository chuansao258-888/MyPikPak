#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use std::sync::{Arc, atomic::Ordering};

use mypikpak_core::settings::StoredPreferenceValue;
use mypikpak_domain::{
    error::DomainError,
    settings::{
        LoginItemOutcome, NotificationPermission, PreferenceKey, PreferenceValue,
        SettingsApplyStatus,
    },
};
use settings_common::{SettingsFixture, with_timeout};

#[tokio::test]
async fn os_bound_launch_at_login_applies_os_first_handles_denied_and_rolls_back_on_store_fail() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    let res = with_timeout(f.service.update(
        &sid,
        PreferenceKey::DesktopLaunchAtLogin,
        PreferenceValue::Bool(true),
    ))
    .await
    .unwrap();
    assert_eq!(res, SettingsApplyStatus::Applied);
    assert!(f.login_item.is_enabled());
    assert_eq!(
        f.store.get_stored(PreferenceKey::DesktopLaunchAtLogin),
        Some(StoredPreferenceValue::Bool(true))
    );

    *f.login_item.outcome.lock().unwrap() = LoginItemOutcome::Denied;
    let denied = with_timeout(f.service.update(
        &sid,
        PreferenceKey::DesktopLaunchAtLogin,
        PreferenceValue::Bool(false),
    ))
    .await
    .unwrap();
    assert_eq!(denied, SettingsApplyStatus::OsDenied);
    assert_eq!(
        f.store.get_stored(PreferenceKey::DesktopLaunchAtLogin),
        Some(StoredPreferenceValue::Bool(true))
    );

    *f.login_item.outcome.lock().unwrap() = LoginItemOutcome::Applied;
    f.store.fail_put.store(true, Ordering::Relaxed);
    let store_fail = with_timeout(f.service.update(
        &sid,
        PreferenceKey::DesktopLaunchAtLogin,
        PreferenceValue::Bool(false),
    ))
    .await
    .unwrap();
    assert_eq!(store_fail, SettingsApplyStatus::StorageFailed);
    // OS state rolled back to `true` after store failure.
    assert!(f.login_item.is_enabled());
}

#[tokio::test]
async fn os_bound_magnet_protocol_uses_its_own_port_and_rolls_back_on_store_fail() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // Default is off: taking over the browser handler is opt-in (MAG-1e).
    assert_eq!(
        f.store.get_stored(PreferenceKey::DesktopMagnetProtocol),
        None
    );
    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert_eq!(
        snap.entries
            .iter()
            .find(|entry| entry.key == PreferenceKey::DesktopMagnetProtocol)
            .map(|entry| entry.value.clone()),
        Some(PreferenceValue::Bool(false))
    );

    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::DesktopMagnetProtocol,
            PreferenceValue::Bool(true),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert!(f.magnet_protocol.is_enabled());
    // The login-item port must not be touched by the protocol toggle.
    assert_eq!(f.login_item.calls.lock().unwrap().len(), 0);
    assert_eq!(
        f.store.get_stored(PreferenceKey::DesktopMagnetProtocol),
        Some(StoredPreferenceValue::Bool(true))
    );

    f.magnet_protocol.set_outcome(LoginItemOutcome::Denied);
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::DesktopMagnetProtocol,
            PreferenceValue::Bool(false),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::OsDenied
    );
    assert_eq!(
        f.store.get_stored(PreferenceKey::DesktopMagnetProtocol),
        Some(StoredPreferenceValue::Bool(true))
    );

    f.magnet_protocol.set_outcome(LoginItemOutcome::Applied);
    f.store.fail_put.store(true, Ordering::Relaxed);
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::DesktopMagnetProtocol,
            PreferenceValue::Bool(false),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::StorageFailed
    );
    assert_eq!(
        f.magnet_protocol.calls(),
        [true, false, false, true],
        "store failure rolls the OS state back"
    );

    // Only Bool input is accepted, mirroring the other OS-bound key.
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::DesktopMagnetProtocol,
            PreferenceValue::Int(1),
        ))
        .await,
        Err(DomainError::InvalidInput)
    );
}

#[tokio::test]
async fn runtime_bound_keys_store_then_apply_and_rollback_on_runtime_failure() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    for (key, value, consumer_tag) in [
        (
            PreferenceKey::GeneralPreventSleep,
            PreferenceValue::Bool(false),
            "prevent_sleep",
        ),
        (
            PreferenceKey::GeneralClipboardMagnet,
            PreferenceValue::Bool(false),
            "clipboard_magnet",
        ),
        (
            PreferenceKey::GeneralClipboardShare,
            PreferenceValue::Bool(false),
            "clipboard_share",
        ),
        (
            PreferenceKey::TransferMaxConcurrent,
            PreferenceValue::Int(5),
            "max_concurrent",
        ),
        (
            PreferenceKey::TransferGlobalRateLimitKib,
            PreferenceValue::Int(2048),
            "rate_limit",
        ),
        (
            PreferenceKey::NotificationsTaskCompleted,
            PreferenceValue::Bool(false),
            "notifications",
        ),
        (
            PreferenceKey::NotificationsTaskFailed,
            PreferenceValue::Bool(false),
            "notifications",
        ),
    ] {
        let ok = with_timeout(f.service.update(&sid, key, value.clone()))
            .await
            .unwrap();
        assert_eq!(ok, SettingsApplyStatus::Applied);

        f.consumers.fail_on.lock().unwrap().insert(consumer_tag);
        let rollback_val = match value {
            PreferenceValue::Bool(b) => PreferenceValue::Bool(!b),
            PreferenceValue::Int(_) if key == PreferenceKey::TransferMaxConcurrent => {
                PreferenceValue::Int(2)
            }
            PreferenceValue::Int(_) => PreferenceValue::Int(4096),
            other => other,
        };
        let fail = with_timeout(f.service.update(&sid, key, rollback_val))
            .await
            .unwrap();
        assert_eq!(fail, SettingsApplyStatus::RuntimeApplyFailed);
        f.consumers.fail_on.lock().unwrap().remove(consumer_tag);
    }

    *f.notifications.perm.lock().unwrap() = NotificationPermission::Denied;
    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert_eq!(
        snap.summary.notification_permission,
        NotificationPermission::Denied
    );
}

#[tokio::test]
async fn restart_and_immediate_preference_rows_cover_success_and_storage_failure() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    for (key, val) in [
        (
            PreferenceKey::DesktopGpuAcceleration,
            PreferenceValue::Bool(false),
        ),
        (
            PreferenceKey::DesktopCompatRendering,
            PreferenceValue::Bool(true),
        ),
    ] {
        let res = with_timeout(f.service.update(&sid, key, val.clone()))
            .await
            .unwrap();
        assert_eq!(res, SettingsApplyStatus::SavedRequiresRestart);

        f.store.fail_put.store(true, Ordering::Relaxed);
        let fail = with_timeout(f.service.update(&sid, key, val))
            .await
            .unwrap();
        assert_eq!(fail, SettingsApplyStatus::StorageFailed);
        f.store.fail_put.store(false, Ordering::Relaxed);
    }

    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceBlur,
            PreferenceValue::Int(12),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceBrightness,
            PreferenceValue::Int(115),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceTransparency,
            PreferenceValue::Int(80),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::AppearanceSidebarBlur,
            PreferenceValue::Int(40),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::TransferAskBeforeDownload,
            PreferenceValue::Bool(false),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
}

#[tokio::test]
async fn registry_validation_rejects_bad_ranges_steps_and_mismatched_types() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    for (key, bad_val) in [
        (PreferenceKey::AppearanceBlur, PreferenceValue::Int(-1)),
        (PreferenceKey::AppearanceBlur, PreferenceValue::Int(25)),
        (
            PreferenceKey::AppearanceBrightness,
            PreferenceValue::Int(55),
        ),
        (
            PreferenceKey::AppearanceBrightness,
            PreferenceValue::Int(103),
        ),
        (
            PreferenceKey::AppearanceBrightness,
            PreferenceValue::Int(125),
        ),
        (
            PreferenceKey::AppearanceTransparency,
            PreferenceValue::Int(-1),
        ),
        (
            PreferenceKey::AppearanceTransparency,
            PreferenceValue::Int(101),
        ),
        (
            PreferenceKey::AppearanceSidebarBlur,
            PreferenceValue::Int(-1),
        ),
        (
            PreferenceKey::AppearanceSidebarBlur,
            PreferenceValue::Int(41),
        ),
        (
            PreferenceKey::TransferMaxConcurrent,
            PreferenceValue::Int(4),
        ),
        (
            PreferenceKey::TransferMaxConcurrent,
            PreferenceValue::Int(0),
        ),
        (
            PreferenceKey::TransferGlobalRateLimitKib,
            PreferenceValue::Int(-1),
        ),
        (
            PreferenceKey::TransferGlobalRateLimitKib,
            PreferenceValue::Int(1_048_577),
        ),
        (PreferenceKey::DesktopLaunchAtLogin, PreferenceValue::Int(1)),
    ] {
        assert_eq!(
            with_timeout(f.service.update(&sid, key, bad_val)).await,
            Err(DomainError::InvalidInput),
            "expected InvalidInput for {key:?}"
        );
    }
}

#[tokio::test]
async fn corruption_recovery_reports_recovered_keys_and_falls_back_to_defaults() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    f.store
        .corrupted
        .lock()
        .unwrap()
        .push(PreferenceKey::AppearanceBlur);
    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert_eq!(snap.recovered_keys, vec![PreferenceKey::AppearanceBlur]);
    let blur = snap
        .entries
        .iter()
        .find(|e| e.key == PreferenceKey::AppearanceBlur)
        .unwrap();
    assert_eq!(blur.value, PreferenceValue::Int(0));

    f.store
        .corrupted
        .lock()
        .unwrap()
        .push(PreferenceKey::AppearanceSidebarBlur);
    let sidebar_snap = with_timeout(f.service.get(&sid)).await.unwrap();
    let sidebar_blur = sidebar_snap
        .entries
        .iter()
        .find(|e| e.key == PreferenceKey::AppearanceSidebarBlur)
        .unwrap();
    assert_eq!(sidebar_blur.value, PreferenceValue::Int(28));
}

#[tokio::test]
async fn concurrent_updates_of_same_key_are_serialized() {
    let f = Arc::new(SettingsFixture::new(false));
    let sid = f.login("synthetic-a").await;

    let mut handles = Vec::new();
    for val in [1i64, 2, 3, 5, 2, 5, 1] {
        let svc = Arc::clone(&f);
        let sid = sid.clone();
        handles.push(tokio::spawn(async move {
            with_timeout(svc.service.update(
                &sid,
                PreferenceKey::TransferMaxConcurrent,
                PreferenceValue::Int(val),
            ))
            .await
            .unwrap()
        }));
    }
    for handle in handles {
        assert_eq!(
            with_timeout(handle).await.unwrap(),
            SettingsApplyStatus::Applied
        );
    }
    let stored = f
        .store
        .get_stored(PreferenceKey::TransferMaxConcurrent)
        .unwrap();
    let last_consumer = *f.consumers.max_concurrent.lock().unwrap().last().unwrap() as i64;
    assert_eq!(stored, StoredPreferenceValue::Int(last_consumer));
}

#[tokio::test]
async fn notification_keys_share_lock_and_never_push_stale_pair() {
    let f = Arc::new(SettingsFixture::new(false));
    let sid = f.login("synthetic-a").await;

    let f1 = Arc::clone(&f);
    let s1 = sid.clone();
    let f2 = Arc::clone(&f);
    let s2 = sid.clone();
    let (r1, r2) = tokio::join!(
        with_timeout(f1.service.update(
            &s1,
            PreferenceKey::NotificationsTaskCompleted,
            PreferenceValue::Bool(false),
        )),
        with_timeout(f2.service.update(
            &s2,
            PreferenceKey::NotificationsTaskFailed,
            PreferenceValue::Bool(false),
        )),
    );
    assert_eq!(r1.unwrap(), SettingsApplyStatus::Applied);
    assert_eq!(r2.unwrap(), SettingsApplyStatus::Applied);
    assert_eq!(
        f.consumers.notifications.lock().unwrap().last().copied(),
        Some((false, false))
    );
}

#[tokio::test]
async fn os_bound_unknown_restores_previous_os_state_before_returning_os_denied() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::DesktopLaunchAtLogin,
            PreferenceValue::Bool(true),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );

    *f.login_item.outcome.lock().unwrap() = LoginItemOutcome::Unknown;
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::DesktopLaunchAtLogin,
            PreferenceValue::Bool(false),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::OsDenied
    );
    assert_eq!(
        f.login_item.calls.lock().unwrap().as_slice(),
        [true, false, true]
    );
}
