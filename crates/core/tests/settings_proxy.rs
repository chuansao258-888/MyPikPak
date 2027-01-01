#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod settings_common;

use std::{
    sync::{Arc, atomic::Ordering, mpsc},
    time::Duration,
};

use mypikpak_core::settings::{PROXY_PASSWORD_SLOT, StoredPreferenceValue};
use mypikpak_domain::{
    error::DomainError,
    settings::{
        CustomProxyEndpoint, PreferenceKey, PreferenceValue, ProxyConfig, ProxyMode, ProxyProtocol,
        ProxyTestOutcome, ProxyValue, SecretText, SettingsApplyStatus,
    },
};
use settings_common::{SettingsFixture, with_timeout};

fn custom_proxy(host: &str, port: u16, password: Option<&str>) -> ProxyValue {
    ProxyValue {
        mode: ProxyMode::Custom,
        custom: Some(CustomProxyEndpoint {
            protocol: ProxyProtocol::Socks5,
            host: host.to_owned(),
            port,
            username: Some("alice".to_owned()),
        }),
        password: password.map(SecretText::new),
        clear_password: false,
    }
}

#[tokio::test]
async fn qr_w1_slow_store_does_not_block_the_runtime() {
    let f = Arc::new(SettingsFixture::new(false));
    let sid = f.login("synthetic-a").await;
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    *f.store.put_gate.lock().unwrap() = Some(settings_common::PutGate {
        entered: entered_tx,
        release: release_rx,
    });
    let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
    let (progress_tx, progress_rx) = mpsc::channel::<()>();
    let progress = tokio::spawn(async move {
        if go_rx.await.is_ok() {
            let _ = progress_tx.send(());
        }
    });
    let updater = {
        let f = Arc::clone(&f);
        let sid = sid.clone();
        tokio::spawn(async move {
            f.service
                .update(
                    &sid,
                    PreferenceKey::NetworkProxy,
                    PreferenceValue::Proxy(custom_proxy("127.0.0.1", 1080, None)),
                )
                .await
        })
    };
    let helper = std::thread::spawn(move || -> bool {
        if entered_rx.recv_timeout(Duration::from_secs(5)).is_err() {
            let _ = release_tx.send(());
            return false;
        }
        let _ = go_tx.send(());
        let progressed = progress_rx.recv_timeout(Duration::from_secs(1)).is_ok();
        let _ = release_tx.send(());
        progressed
    });
    let progressed = tokio::task::spawn_blocking(move || helper.join().expect("helper thread"))
        .await
        .expect("join helper");
    let outcome = tokio::time::timeout(Duration::from_secs(5), updater)
        .await
        .expect("update finishes after release")
        .expect("update task")
        .unwrap();
    let _ = progress.await;
    assert!(
        progressed,
        "another tokio task must make progress while the store is gated"
    );
    assert_eq!(outcome, SettingsApplyStatus::Applied);
}

#[tokio::test]
async fn proxy_save_order_and_failure_at_each_step_preserves_old_config_and_password() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    // Seed initial working custom proxy + password.
    let initial = custom_proxy("127.0.0.1", 1080, Some("old-secret-pw"));
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::NetworkProxy,
            PreferenceValue::Proxy(initial),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );

    // 1. Validation failure: tester not called, old config & password preserved.
    let calls_before = f.proxy_tester.calls.load(Ordering::Relaxed);
    let bad = custom_proxy("", 0, Some("new-secret"));
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::NetworkProxy,
            PreferenceValue::Proxy(bad),
        ))
        .await,
        Err(DomainError::InvalidInput)
    );
    assert_eq!(f.proxy_tester.calls.load(Ordering::Relaxed), calls_before);
    assert_eq!(
        f.secrets
            .slots
            .lock()
            .unwrap()
            .get(PROXY_PASSWORD_SLOT)
            .unwrap()
            .expose(),
        "old-secret-pw"
    );

    // 2. Test failure: returns ProxyTestFailed { active_label }, secret & store untouched.
    *f.proxy_tester.result.lock().unwrap() = Err("connection_refused".to_owned());
    let candidate = custom_proxy("10.0.0.2", 8080, Some("new-secret"));
    let test_fail = with_timeout(f.service.update(
        &sid,
        PreferenceKey::NetworkProxy,
        PreferenceValue::Proxy(candidate.clone()),
    ))
    .await
    .unwrap();
    assert_eq!(
        test_fail,
        SettingsApplyStatus::ProxyTestFailed {
            active_label: "socks5://127.0.0.1:1080".to_owned(),
            code: "connection_refused".to_owned(),
        }
    );
    assert_eq!(
        f.secrets
            .slots
            .lock()
            .unwrap()
            .get(PROXY_PASSWORD_SLOT)
            .unwrap()
            .expose(),
        "old-secret-pw"
    );
    *f.proxy_tester.result.lock().unwrap() = Ok(());

    // 3. SecretStore failure: store untouched, old config & password kept.
    f.secrets.fail_set.store(true, Ordering::Relaxed);
    let secret_fail = with_timeout(f.service.update(
        &sid,
        PreferenceKey::NetworkProxy,
        PreferenceValue::Proxy(candidate.clone()),
    ))
    .await
    .unwrap();
    assert_eq!(secret_fail, SettingsApplyStatus::StorageFailed);
    assert_eq!(
        f.secrets
            .slots
            .lock()
            .unwrap()
            .get(PROXY_PASSWORD_SLOT)
            .unwrap()
            .expose(),
        "old-secret-pw"
    );
    f.secrets.fail_set.store(false, Ordering::Relaxed);

    // 4. PreferenceStore failure: secret rolled back to old password, old config kept.
    f.store.fail_put.store(true, Ordering::Relaxed);
    let store_fail = with_timeout(f.service.update(
        &sid,
        PreferenceKey::NetworkProxy,
        PreferenceValue::Proxy(candidate.clone()),
    ))
    .await
    .unwrap();
    assert_eq!(store_fail, SettingsApplyStatus::StorageFailed);
    assert_eq!(
        f.secrets
            .slots
            .lock()
            .unwrap()
            .get(PROXY_PASSWORD_SLOT)
            .unwrap()
            .expose(),
        "old-secret-pw"
    );
    f.store.fail_put.store(false, Ordering::Relaxed);

    // 5. ProxyConsumer failure: store and secret rolled back to old config and old password.
    f.proxy_consumer.fail.store(true, Ordering::Relaxed);
    let consumer_fail = with_timeout(f.service.update(
        &sid,
        PreferenceKey::NetworkProxy,
        PreferenceValue::Proxy(candidate),
    ))
    .await
    .unwrap();
    assert_eq!(consumer_fail, SettingsApplyStatus::RuntimeApplyFailed);
    assert_eq!(
        f.secrets
            .slots
            .lock()
            .unwrap()
            .get(PROXY_PASSWORD_SLOT)
            .unwrap()
            .expose(),
        "old-secret-pw"
    );
    assert_eq!(
        f.store.get_stored(PreferenceKey::NetworkProxy),
        Some(StoredPreferenceValue::Proxy(ProxyConfig {
            mode: ProxyMode::Custom,
            custom: Some(CustomProxyEndpoint {
                protocol: ProxyProtocol::Socks5,
                host: "127.0.0.1".to_owned(),
                port: 1080,
                username: Some("alice".to_owned()),
            }),
        }))
    );
}

#[tokio::test]
async fn px_13_none_and_system_save_without_network_test() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;
    for mode in [ProxyMode::None, ProxyMode::System] {
        let before = f.proxy_tester.calls.load(Ordering::Relaxed);
        let value = ProxyValue {
            mode,
            custom: None,
            password: None,
            clear_password: false,
        };
        assert_eq!(
            with_timeout(f.service.update(
                &sid,
                PreferenceKey::NetworkProxy,
                PreferenceValue::Proxy(value)
            ))
            .await
            .unwrap(),
            SettingsApplyStatus::Applied
        );
        assert_eq!(f.proxy_tester.calls.load(Ordering::Relaxed), before);
    }
}

#[test]
fn px_02_https_proxy_rejected() {
    let config = ProxyConfig {
        mode: ProxyMode::Custom,
        custom: Some(CustomProxyEndpoint {
            protocol: ProxyProtocol::Https,
            host: "proxy.local".into(),
            port: 443,
            username: None,
        }),
    };
    assert_eq!(
        mypikpak_core::settings::registry::validate_proxy_config(&config),
        Err(DomainError::InvalidInput)
    );
}

#[test]
fn px_08_no_password_in_label_logs_or_errors() {
    let value = ProxyValue {
        mode: ProxyMode::Custom,
        custom: Some(CustomProxyEndpoint {
            protocol: ProxyProtocol::Http,
            host: "proxy.local".into(),
            port: 8080,
            username: Some("visible-user".into()),
        }),
        password: Some(SecretText::new("top-secret")),
        clear_password: false,
    };
    assert_eq!(value.config().label(), "http://proxy.local:8080");
    assert!(!format!("{value:?}").contains("top-secret"));
    assert!(!format!("{:?}", DomainError::InvalidInput).contains("top-secret"));
}

#[tokio::test]
async fn test_proxy_does_not_commit_and_secret_never_appears_in_debug() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    let secret_str = "super-sensitive-proxy-password-999";
    let candidate = custom_proxy("127.0.0.1", 9050, Some(secret_str));
    let debug_val = format!("{candidate:?}");
    assert!(!debug_val.contains(secret_str));
    assert!(debug_val.contains("[REDACTED]"));

    let outcome = with_timeout(f.service.test_proxy(&sid, candidate))
        .await
        .unwrap();
    assert_eq!(
        outcome,
        ProxyTestOutcome::Ok {
            label: "socks5://127.0.0.1:9050".to_owned()
        }
    );
    assert!(f.store.get_stored(PreferenceKey::NetworkProxy).is_none());
    assert!(f.secrets.slots.lock().unwrap().is_empty());
}

#[tokio::test]
async fn proxy_test_and_save_reuse_saved_password_when_form_omits_it() {
    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;

    let initial = custom_proxy("127.0.0.1", 1080, Some("saved-pw"));
    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::NetworkProxy,
            PreferenceValue::Proxy(initial),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );

    let keep_pw = custom_proxy("127.0.0.1", 8080, None);
    with_timeout(f.service.test_proxy(&sid, keep_pw.clone()))
        .await
        .unwrap();
    assert_eq!(
        f.proxy_tester.last_password.lock().unwrap().as_deref(),
        Some("saved-pw")
    );

    assert_eq!(
        with_timeout(f.service.update(
            &sid,
            PreferenceKey::NetworkProxy,
            PreferenceValue::Proxy(keep_pw),
        ))
        .await
        .unwrap(),
        SettingsApplyStatus::Applied
    );
    assert_eq!(
        f.proxy_tester.last_password.lock().unwrap().as_deref(),
        Some("saved-pw")
    );
    assert_eq!(
        f.proxy_consumer
            .applied
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .as_deref(),
        Some("saved-pw")
    );
}

#[tokio::test]
async fn categories_omit_playback_and_hide_proxy_when_ports_missing_and_apply_requires_both() {
    use mypikpak_core::settings::{BuildInfo, SettingsPorts, SettingsService};
    use mypikpak_domain::settings::SettingsCategory;

    let f = SettingsFixture::new(false);
    let sid = f.login("synthetic-a").await;
    let snap = with_timeout(f.service.get(&sid)).await.unwrap();
    assert!(!snap.categories.contains(&SettingsCategory::Playback));
    assert!(snap.categories.contains(&SettingsCategory::Proxy));

    let partial_svc = SettingsService::new(SettingsPorts {
        capability: std::sync::Arc::new(
            mypikpak_core::capability::CapabilityService::new(
                settings_common::CATALOG,
                &[(
                    mypikpak_core::session::LOGIN_OPERATION,
                    mypikpak_core::capability::AdapterKind::Fake,
                )],
            )
            .unwrap(),
        ),
        session: f.session.clone(),
        store: f.store.clone(),
        secrets: Some(f.secrets.clone()),
        login_item: None,
        magnet_protocol: None,
        cli_switch: None,
        notifications: None,
        directory_grants: None,
        wallpaper: None,
        wallpaper_source: None,
        consumers: None,
        proxy_tester: Some(f.proxy_tester.clone()),
        proxy_consumer: None,
        update_feed: None,
        search_cache: None,
        clock: f.clock.clone(),
        build_info: BuildInfo::default(),
    });
    let snap2 = with_timeout(partial_svc.get(&sid)).await.unwrap();
    assert!(!snap2.categories.contains(&SettingsCategory::Playback));
    assert!(!snap2.categories.contains(&SettingsCategory::Proxy));
    assert_eq!(
        with_timeout(partial_svc.update(
            &sid,
            PreferenceKey::NetworkProxy,
            PreferenceValue::Proxy(custom_proxy("127.0.0.1", 1080, None)),
        ))
        .await,
        Err(DomainError::UnsupportedCapability)
    );
}
