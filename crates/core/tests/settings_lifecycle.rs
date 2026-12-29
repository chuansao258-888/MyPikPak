#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use mypikpak_core::{
    session::{LogoutInput, SignedOutReason},
    settings::StoredPreferenceValue,
    transfers::PowerSignal,
};
use mypikpak_domain::{
    error::DomainError,
    settings::{PreferenceKey, PreferenceValue, UpdateCheckResult},
};
use settings_common::{SettingsFixture, with_timeout};

#[tokio::test]
async fn session_fence_and_update_check_semantics() {
    let f_off = SettingsFixture::new(false);
    let sid_off = f_off.login("synthetic-a").await;
    assert_eq!(
        with_timeout(f_off.service.check_update(&sid_off))
            .await
            .unwrap(),
        UpdateCheckResult::Unavailable
    );
    assert_eq!(
        with_timeout(f_off.service.get("stale-session")).await,
        Err(DomainError::SessionChanged)
    );
    assert_eq!(
        with_timeout(f_off.service.update(
            "",
            PreferenceKey::AppearanceBlur,
            PreferenceValue::Int(1)
        ))
        .await,
        Err(DomainError::InvalidInput)
    );

    let f_on = SettingsFixture::new(true);
    let sid_on = f_on.login("synthetic-a").await;
    *f_on.update_feed.result.lock().unwrap() = Ok(UpdateCheckResult::Available {
        version: "2.0.0".to_owned(),
        notes: None,
    });
    assert_eq!(
        with_timeout(f_on.service.check_update(&sid_on))
            .await
            .unwrap(),
        UpdateCheckResult::Available {
            version: "2.0.0".to_owned(),
            notes: None,
        }
    );
    *f_on.update_feed.result.lock().unwrap() = Err(DomainError::NetworkFailed);
    assert_eq!(
        with_timeout(f_on.service.check_update(&sid_on)).await,
        Err(DomainError::NetworkFailed)
    );
}

#[tokio::test]
async fn signed_out_reason_lifecycle_sets_on_logout_and_clears_on_login() {
    let f = SettingsFixture::new(false);
    let initial = with_timeout(f.session.restore_or_get_session())
        .await
        .unwrap();
    assert_eq!(initial.signed_out_reason, None);

    let sid = f.login("synthetic-a").await;
    let authed = with_timeout(f.session.restore_or_get_session())
        .await
        .unwrap();
    assert_eq!(authed.signed_out_reason, None);

    with_timeout(f.session.logout(LogoutInput {
        expected_session_id: Some(sid),
        attempt_id: None,
        retry_revision: None,
    }))
    .await
    .unwrap();
    let logged_out = with_timeout(f.session.restore_or_get_session())
        .await
        .unwrap();
    assert_eq!(
        logged_out.signed_out_reason,
        Some(SignedOutReason::ExplicitLogout)
    );

    let _sid2 = f.login("synthetic-a").await;
    let relogged = with_timeout(f.session.restore_or_get_session())
        .await
        .unwrap();
    assert_eq!(relogged.signed_out_reason, None);
}

#[test]
fn power_signal_prevent_sleep_switch_forces_false_when_off() {
    let (signal, mut rx) = PowerSignal::new();
    assert!(!*rx.borrow_and_update());

    signal.set_active(true);
    assert!(*rx.borrow_and_update());

    signal.set_prevent_sleep(false);
    assert!(!*rx.borrow_and_update());

    signal.set_active(false);
    signal.set_active(true);
    assert!(!*rx.borrow_and_update());

    signal.set_prevent_sleep(true);
    assert!(*rx.borrow_and_update());
}

#[tokio::test]
async fn apply_persisted_applies_runtime_and_proxy_falls_back_on_corruption_and_reports_failed_keys()
 {
    use mypikpak_core::settings::PROXY_PASSWORD_SLOT;
    use mypikpak_domain::settings::{
        CustomProxyEndpoint, PreferenceScope, ProxyConfig, ProxyMode, ProxyProtocol, SecretText,
    };

    let f = SettingsFixture::new(false);
    f.store.entries.lock().unwrap().insert(
        ("device".to_owned(), PreferenceKey::TransferMaxConcurrent),
        mypikpak_core::settings::StoredPreference {
            value: StoredPreferenceValue::Int(5),
            version: 1,
            updated_at_ms: 100,
        },
    );
    f.store.entries.lock().unwrap().insert(
        ("device".to_owned(), PreferenceKey::NetworkProxy),
        mypikpak_core::settings::StoredPreference {
            value: StoredPreferenceValue::Proxy(ProxyConfig {
                mode: ProxyMode::Custom,
                custom: Some(CustomProxyEndpoint {
                    protocol: ProxyProtocol::Http,
                    host: "127.0.0.1".to_owned(),
                    port: 8888,
                    username: None,
                }),
            }),
            version: 1,
            updated_at_ms: 100,
        },
    );
    f.secrets
        .slots
        .lock()
        .unwrap()
        .insert(PROXY_PASSWORD_SLOT.to_owned(), SecretText::new("boot-pw"));
    f.consumers.fail_on.lock().unwrap().insert("rate_limit");

    let failed = with_timeout(f.service.apply_persisted()).await;
    assert_eq!(failed, vec![PreferenceKey::TransferGlobalRateLimitKib]);
    assert_eq!(
        f.consumers.max_concurrent.lock().unwrap().as_slice(),
        [5, 5]
    );
    assert_eq!(f.consumers.prevent_sleep.lock().unwrap().as_slice(), [true]);
    assert_eq!(
        f.proxy_consumer
            .applied
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .as_deref(),
        Some("boot-pw")
    );
    let _ = PreferenceScope::Device;
}

#[test]
fn default_max_concurrent_matches_transfers_constant() {
    assert_eq!(
        mypikpak_core::settings::registry::DEFAULT_MAX_CONCURRENT_TRANSFERS,
        mypikpak_core::transfers::state::MAX_ACTIVE_DOWNLOADS as i64
    );
    assert!(matches!(
        mypikpak_core::settings::registry::DEFAULT_MAX_CONCURRENT_TRANSFERS,
        1 | 2 | 3 | 5
    ));
}

#[tokio::test]
async fn power_signal_concurrent_toggles_converge_to_true_atomic_state() {
    let (signal, rx) = PowerSignal::new();
    let s1 = signal.clone();
    let s2 = signal.clone();
    let h1 = tokio::spawn(async move {
        for i in 0..50 {
            s1.set_active(i % 2 == 0);
            tokio::task::yield_now().await;
        }
        s1.set_active(true);
    });
    let h2 = tokio::spawn(async move {
        for i in 0..50 {
            s2.set_prevent_sleep(i % 2 == 1);
            tokio::task::yield_now().await;
        }
        s2.set_prevent_sleep(false);
    });
    with_timeout(h1).await.unwrap();
    with_timeout(h2).await.unwrap();
    assert!(!*rx.borrow());
}

#[tokio::test]
async fn lc105_uploads_follow_the_old_number_until_the_user_chooses() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;
    let upload = PreferenceKey::TransferMaxConcurrentUploads;
    let value = |snapshot: mypikpak_domain::settings::SettingsSnapshot| {
        snapshot
            .entries
            .into_iter()
            .find(|entry| entry.key == upload)
            .unwrap()
            .value
    };
    f.store.entries.lock().unwrap().insert(
        ("device".to_owned(), PreferenceKey::TransferMaxConcurrent),
        mypikpak_core::settings::StoredPreference {
            value: StoredPreferenceValue::Int(4),
            version: 1,
            updated_at_ms: 100,
        },
    );
    assert_eq!(
        value(f.service.get(&sid).await.unwrap()),
        PreferenceValue::Int(4)
    );
    assert_eq!(f.store.get_stored(upload), None);
    f.service
        .update(&sid, upload, PreferenceValue::Int(10))
        .await
        .unwrap();
    f.service
        .update(
            &sid,
            PreferenceKey::TransferMaxConcurrent,
            PreferenceValue::Int(2),
        )
        .await
        .unwrap();
    assert_eq!(
        value(f.service.get(&sid).await.unwrap()),
        PreferenceValue::Int(10)
    );
}

#[test]
fn lc105_ranges_of_the_two_numbers() {
    use mypikpak_core::settings::registry::{validate_input, validate_stored};
    for (key, max) in [
        (PreferenceKey::TransferMaxConcurrent, 5),
        (PreferenceKey::TransferMaxConcurrentUploads, 10),
    ] {
        for n in 0..=11 {
            assert_eq!(
                validate_input(key, &PreferenceValue::Int(n)).is_ok(),
                (1..=max).contains(&n)
            );
            assert_eq!(
                validate_stored(key, &StoredPreferenceValue::Int(n)).is_ok(),
                (1..=max).contains(&n)
            );
        }
    }
}

#[tokio::test]
async fn lc105_both_numbers_are_applied_at_the_start_and_on_a_change() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;
    f.service
        .update(
            &sid,
            PreferenceKey::TransferMaxConcurrent,
            PreferenceValue::Int(4),
        )
        .await
        .unwrap();
    f.service
        .update(
            &sid,
            PreferenceKey::TransferMaxConcurrentUploads,
            PreferenceValue::Int(10),
        )
        .await
        .unwrap();
    assert_eq!(
        f.consumers.max_concurrent.lock().unwrap().as_slice(),
        [4, 10]
    );
    f.consumers.max_concurrent.lock().unwrap().clear();
    assert!(f.service.apply_persisted().await.is_empty());
    assert_eq!(
        f.consumers.max_concurrent.lock().unwrap().as_slice(),
        [4, 10]
    );
    f.store
        .fail_put
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let result = f
        .service
        .update(
            &sid,
            PreferenceKey::TransferMaxConcurrentUploads,
            PreferenceValue::Int(3),
        )
        .await
        .unwrap();
    assert_eq!(
        result,
        mypikpak_domain::settings::SettingsApplyStatus::StorageFailed
    );
    assert_eq!(
        f.store
            .get_stored(PreferenceKey::TransferMaxConcurrentUploads),
        Some(StoredPreferenceValue::Int(10))
    );
}

#[tokio::test]
async fn lc105_a_new_download_number_leaves_the_uploads_alone() {
    for (old, new, expected) in [(Some(3), 5, 3), (None, 2, 5)] {
        let f = SettingsFixture::new(false);
        let sid = f.login("synthetic-a").await;
        let download = PreferenceKey::TransferMaxConcurrent;
        let upload = PreferenceKey::TransferMaxConcurrentUploads;
        if let Some(n) = old {
            f.store.entries.lock().unwrap().insert(
                ("device".to_owned(), download),
                mypikpak_core::settings::StoredPreference {
                    value: StoredPreferenceValue::Int(n),
                    version: 1,
                    updated_at_ms: 100,
                },
            );
        }
        assert!(f.service.apply_persisted().await.is_empty());
        f.consumers.max_concurrent.lock().unwrap().clear();
        f.store
            .fail_put
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            f.service
                .update(&sid, download, PreferenceValue::Int(new))
                .await
                .unwrap(),
            mypikpak_domain::settings::SettingsApplyStatus::StorageFailed
        );
        assert_eq!(f.store.get_stored(upload), None);
        assert_eq!(
            f.store.get_stored(download),
            old.map(StoredPreferenceValue::Int)
        );
        assert!(f.consumers.max_concurrent.lock().unwrap().is_empty());
        f.store
            .fail_put
            .store(false, std::sync::atomic::Ordering::Relaxed);
        f.service
            .update(&sid, download, PreferenceValue::Int(new))
            .await
            .unwrap();
        assert_eq!(
            f.store.get_stored(upload),
            Some(StoredPreferenceValue::Int(expected))
        );
        assert_eq!(
            f.consumers.max_concurrent.lock().unwrap().as_slice(),
            [new as u32]
        );
        let entry = f
            .service
            .get(&sid)
            .await
            .unwrap()
            .entries
            .into_iter()
            .find(|e| e.key == upload)
            .unwrap();
        assert_eq!(entry.value, PreferenceValue::Int(expected));
        f.consumers.max_concurrent.lock().unwrap().clear();
        assert!(f.service.apply_persisted().await.is_empty());
        assert_eq!(
            f.consumers.max_concurrent.lock().unwrap().as_slice(),
            [new as u32, expected as u32]
        );
    }
}
