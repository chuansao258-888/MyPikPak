#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::Arc;

use mypikpak_core::{
    search::SearchIndexStore,
    settings::{PreferenceStore, SettingsPorts},
};
use mypikpak_desktop::{
    platform::{
        credentials::FakeCredentialStore, secrets::InMemorySecretStore,
        wallpaper::WindowsWallpaperStore,
    },
    wiring::{
        AppState, DATABASE_FILE, SearchAssembly, SettingsAssembly, UnavailablePreferenceStore,
        bootstrap_database_path, prune_wallpapers, settings::InMemoryPreferenceStore,
    },
};
use mypikpak_domain::{
    error::DomainError,
    settings::{
        LoginItemState, PreferenceKey, PreferenceScope, PreferenceValue, SettingsApplyStatus,
        SettingsCategory, UpdateCheckResult,
    },
};
use mypikpak_provider_fake::{
    auth::Account,
    search::{FakeSearchSource, SearchScenario},
    settings::{
        FakeCliSwitchPort, FakeLoginItemPort, FakeMagnetProtocolPort, FakeNotificationPort,
        FakeProxyConsumer, FakeProxyTester, FakeUpdateFeed,
    },
};
use mypikpak_storage_sqlite::SqliteTransferStore;

#[test]
fn settings_wiring_connects_runtime_consumers_grants_cache_and_release_defaults() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let db_store =
            Arc::new(SqliteTransferStore::open(&dir.path().join("prefs.sqlite")).unwrap());
        let search_source = Arc::new(FakeSearchSource::new(SearchScenario::Normal, None));
        let wallpaper_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
            dir.path().to_path_buf(),
        ));

        let release_like_state = AppState::with_settings_services(
            "settings-wiring-release".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(
                Some(search_source.clone()),
                Some(db_store.clone() as Arc<dyn SearchIndexStore>),
                None,
            ),
            SettingsAssembly {
                store: db_store.clone() as Arc<dyn PreferenceStore>,
                secrets: Some(Arc::new(InMemorySecretStore::default())),
                login_item: Some(Arc::new(FakeLoginItemPort::default())),
                magnet_protocol: Some(Arc::new(FakeMagnetProtocolPort::default())),
                cli_switch: Some(Arc::new(FakeCliSwitchPort::default())),
                notifications: Some(Arc::new(FakeNotificationPort::default())),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            Some(wallpaper_store),
            None,
        )
        .unwrap();

        let projection = release_like_state
            .session
            .restore_or_get_session()
            .await
            .unwrap();
        let sid = projection.session.unwrap().session_id;

        // Release-like wiring: proxy category hidden, update unavailable, summary unavailable.
        let snapshot = release_like_state.settings.get(&sid).await.unwrap();
        assert_eq!(snapshot.summary.version, env!("CARGO_PKG_VERSION"));
        assert!(!snapshot.summary.proxy_available);
        assert!(!snapshot.summary.update_available);
        assert!(!snapshot.categories.contains(&SettingsCategory::Proxy));
        assert_eq!(
            release_like_state
                .settings
                .check_update(&sid)
                .await
                .unwrap(),
            UpdateCheckResult::Unavailable
        );
        let summary = release_like_state
            .account
            .get_security_summary(&sid)
            .await
            .unwrap();
        assert!(!summary.summary_available);

        // RuntimeConsumers + apply_persisted: clipboard magnet, prevent_sleep, max_concurrent, rate_limit.
        db_store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::GeneralClipboardMagnet,
                &mypikpak_core::settings::StoredPreferenceValue::Bool(false),
                1,
                100,
            )
            .unwrap();
        let failed = release_like_state.settings.apply_persisted().await;
        assert!(failed.is_empty());
        assert!(
            release_like_state
                .clipboard_magnet_grant("workspace", &sid)
                .is_none()
        );

        let status = release_like_state
            .settings
            .update(
                &sid,
                PreferenceKey::TransferMaxConcurrent,
                mypikpak_domain::settings::PreferenceValue::Int(5),
            )
            .await
            .unwrap();
        assert_eq!(status, SettingsApplyStatus::Applied);

        // SearchCachePort wiring: clear_account succeeds against SearchService and compacts storage.
        let cleared = release_like_state.settings.clear_cache(&sid).await.unwrap();
        assert!(cleared.cleared);
        assert_eq!(db_store.compact_after_clear_count_for_test(), 1);
    });
}

#[test]
fn settings_wiring_dev_fakes_enable_proxy_and_update() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let wallpaper_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
            dir.path().to_path_buf(),
        ));
        let state = AppState::with_settings_services(
            "settings-wiring-dev".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: Some(Arc::new(InMemorySecretStore::default())),
                login_item: Some(Arc::new(FakeLoginItemPort::default())),
                magnet_protocol: Some(Arc::new(FakeMagnetProtocolPort::default())),
                cli_switch: Some(Arc::new(FakeCliSwitchPort::default())),
                notifications: Some(Arc::new(FakeNotificationPort::default())),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: Some(Arc::new(FakeProxyTester::default())),
                proxy_consumer: Some(Arc::new(FakeProxyConsumer::default())),
                update_feed: Some(Arc::new(FakeUpdateFeed::default())),
            },
            Some(wallpaper_store),
            None,
        )
        .unwrap();

        let sid = state
            .session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let snapshot = state.settings.get(&sid).await.unwrap();
        assert!(snapshot.summary.proxy_available);
        assert!(snapshot.summary.update_available);
        assert!(snapshot.categories.contains(&SettingsCategory::Proxy));
        assert_eq!(
            state.settings.check_update(&sid).await.unwrap(),
            UpdateCheckResult::UpToDate
        );
        let _ = std::mem::size_of::<SettingsPorts>();
    });
}

/// MAG-1E: the assembled `desktop.magnet_protocol` row is OS-bound — the port
/// is applied first and the readonly summary reports what the OS actually says.
#[test]
fn mag1e_magnet_protocol_toggle_applies_the_port_and_reports_state() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let wallpaper_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
            dir.path().to_path_buf(),
        ));
        let magnet_protocol = Arc::new(FakeMagnetProtocolPort::default());
        let state = AppState::with_settings_services(
            "settings-wiring-magnet-protocol".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: Some(Arc::new(InMemorySecretStore::default())),
                login_item: Some(Arc::new(FakeLoginItemPort::default())),
                magnet_protocol: Some(magnet_protocol.clone()),
                cli_switch: Some(Arc::new(FakeCliSwitchPort::default())),
                notifications: Some(Arc::new(FakeNotificationPort::default())),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            Some(wallpaper_store),
            None,
        )
        .unwrap();
        let sid = state
            .session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;

        // Opt-in default: off, and the OS says the same.
        let snapshot = state.settings.get(&sid).await.unwrap();
        assert_eq!(
            snapshot
                .entries
                .iter()
                .find(|entry| entry.key == PreferenceKey::DesktopMagnetProtocol)
                .map(|entry| entry.value.clone()),
            Some(PreferenceValue::Bool(false))
        );
        assert_eq!(
            snapshot.summary.magnet_protocol_state,
            LoginItemState::Disabled
        );

        assert_eq!(
            state
                .settings
                .update(
                    &sid,
                    PreferenceKey::DesktopMagnetProtocol,
                    PreferenceValue::Bool(true),
                )
                .await
                .unwrap(),
            SettingsApplyStatus::Applied
        );
        assert!(magnet_protocol.is_enabled());
        assert_eq!(
            state
                .settings
                .get(&sid)
                .await
                .unwrap()
                .summary
                .magnet_protocol_state,
            LoginItemState::Enabled
        );

        // A denied OS write stores nothing (another client may own the key).
        magnet_protocol.set_outcome(mypikpak_domain::settings::LoginItemOutcome::Denied);
        assert_eq!(
            state
                .settings
                .update(
                    &sid,
                    PreferenceKey::DesktopMagnetProtocol,
                    PreferenceValue::Bool(false),
                )
                .await
                .unwrap(),
            SettingsApplyStatus::OsDenied
        );
        assert!(magnet_protocol.is_enabled());
    });
}

#[test]
fn unavailable_preference_store_falls_back_to_defaults_on_load_and_reports_storage_failed_on_save()
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let state = AppState::with_settings_services(
            "settings-unavailable-store".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(UnavailablePreferenceStore),
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                cli_switch: None,
                notifications: None,
                wallpaper: None,
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            None,
            None,
        )
        .unwrap();
        let sid = state
            .session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;

        // apply_persisted uses defaults on load failure.
        assert!(state.settings.apply_persisted().await.is_empty());
        // update refuses to pretend to save and returns StorageFailed.
        let res = state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardMagnet,
                mypikpak_domain::settings::PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        assert_eq!(res, SettingsApplyStatus::StorageFailed);
        // bootstrap_database_path shares DATABASE_FILE.
        assert!(
            bootstrap_database_path()
                .is_some_and(|p| p.file_name().and_then(|n| n.to_str()) == Some(DATABASE_FILE))
        );
        // Load error prevents startup wallpaper pruning (returns Err and deletes nothing).
        let wp_dir = tempfile::tempdir().unwrap();
        let wp_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
            wp_dir.path().to_path_buf(),
        ));
        let png_src = wp_dir.path().join("kept.png");
        std::fs::write(&png_src, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let imported = wp_store.import_from_path(&png_src).unwrap();
        prune_wallpapers(&state.settings, &wp_store).await;
        assert!(
            mypikpak_core::settings::WallpaperStore::resolve(wp_store.as_ref(), &imported.token)
                .await
                .unwrap()
                .is_some()
        );
    });
}

#[test]
fn corrupted_wallpaper_preference_blocks_startup_prune() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        struct CorruptedWallpaperStore;
        impl PreferenceStore for CorruptedWallpaperStore {
            fn load_all(
                &self,
                _scope: &PreferenceScope,
            ) -> Result<
                mypikpak_core::settings::LoadedPreferences,
                mypikpak_domain::error::DomainError,
            > {
                let mut loaded = mypikpak_core::settings::LoadedPreferences::default();
                loaded
                    .corrupted_keys
                    .push(PreferenceKey::AppearanceWallpaper);
                Ok(loaded)
            }
            fn put(
                &self,
                _: &PreferenceScope,
                _: PreferenceKey,
                _: &mypikpak_core::settings::StoredPreferenceValue,
                _: u32,
                _: i64,
            ) -> Result<(), mypikpak_domain::error::DomainError> {
                Ok(())
            }
            fn remove(
                &self,
                _: &PreferenceScope,
                _: PreferenceKey,
            ) -> Result<(), mypikpak_domain::error::DomainError> {
                Ok(())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let wallpaper_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
            dir.path().to_path_buf(),
        ));
        let png_src = dir.path().join("kept.png");
        std::fs::write(&png_src, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let imported = wallpaper_store.import_from_path(&png_src).unwrap();

        let state = AppState::with_settings_services(
            "settings-corrupted-prune".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(CorruptedWallpaperStore),
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                cli_switch: None,
                notifications: None,
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            Some(wallpaper_store.clone()),
            None,
        )
        .unwrap();

        prune_wallpapers(&state.settings, &wallpaper_store).await;
        assert!(
            mypikpak_core::settings::WallpaperStore::resolve(
                wallpaper_store.as_ref(),
                &imported.token
            )
            .await
            .unwrap()
            .is_some()
        );
    });
}

#[test]
fn prune_wallpapers_keeps_referenced_and_removes_unreferenced_hex_orphan() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let pref_store = Arc::new(InMemoryPreferenceStore::default());
        let wallpaper_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
            dir.path().to_path_buf(),
        ));
        let png_src = dir.path().join("ref.png");
        std::fs::write(&png_src, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();
        let kept = wallpaper_store.import_from_path(&png_src).unwrap();
        let orphan = wallpaper_store.import_from_path(&png_src).unwrap();

        pref_store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::AppearanceWallpaper,
                &mypikpak_core::settings::StoredPreferenceValue::Wallpaper(
                    mypikpak_domain::settings::WallpaperSelection::Custom {
                        token: kept.token.clone(),
                        display_name: kept.display_name.clone(),
                    },
                ),
                1,
                100,
            )
            .unwrap();

        let state = AppState::with_settings_services(
            "settings-prune-ok".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: pref_store,
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                cli_switch: None,
                notifications: None,
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            Some(wallpaper_store.clone()),
            None,
        )
        .unwrap();

        prune_wallpapers(&state.settings, &wallpaper_store).await;
        assert!(
            mypikpak_core::settings::WallpaperStore::resolve(wallpaper_store.as_ref(), &kept.token)
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            mypikpak_core::settings::WallpaperStore::resolve(
                wallpaper_store.as_ref(),
                &orphan.token
            )
            .await
            .unwrap()
            .is_none()
        );
    });
}

/// DSP-B06 counterpart to the Settings cache clear: logout is the path that
/// removes the account's display modes (the command, not the store call).
#[test]
fn dsp_f1_logout_ipc_clears_folder_display_modes() {
    use mypikpak_desktop::ipc::export;
    use mypikpak_domain::drive::{FolderDisplayModeUpdate, SortDirection, SortField, ViewType};
    use serde_json::json;
    use tauri::{
        Manager, WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeResponseBody},
        test::{INVOKE_KEY, MockRuntime, mock_builder},
        webview::InvokeRequest,
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // THC-B12 (TL-PR-10): logout must clear the account's persisted links and
    // the provider's links through ThumbnailService::clear_links — these
    // recorders prove the command reaches both.
    #[derive(Default)]
    struct LinkStoreRecorder {
        cleared_accounts: std::sync::Mutex<Vec<String>>,
    }
    impl mypikpak_core::thumbnails::ThumbnailLinkStore for LinkStoreRecorder {
        fn load(
            &self,
            _account: &str,
            _entry_ids: &[String],
            _now_secs: u64,
        ) -> Result<Vec<mypikpak_core::thumbnails::StoredThumbnailLink>, DomainError> {
            Ok(Vec::new())
        }
        fn write_epoch(&self, _account: &str) -> u64 {
            0
        }
        fn put_many(
            &self,
            _account: &str,
            _links: &[mypikpak_core::thumbnails::StoredThumbnailLink],
            _epoch: u64,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        fn retire(
            &self,
            _account: &str,
            _entry_id: &str,
            _dead_url: &str,
            _now_secs: u64,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        fn purge(&self, _account: &str, _now_secs: u64) -> Result<(), DomainError> {
            Ok(())
        }
        fn clear_account(&self, account: &str) -> Result<(), DomainError> {
            self.cleared_accounts
                .lock()
                .unwrap()
                .push(account.to_owned());
            Ok(())
        }
    }
    #[derive(Default)]
    struct LinkClearingRemote {
        clear_links_calls: std::sync::atomic::AtomicUsize,
    }
    impl mypikpak_core::drive::ThumbnailContentRemote for LinkClearingRemote {
        fn known_links<'a>(
            &'a self,
            _account: &'a mypikpak_domain::session::AccountScope,
            _entry_ids: &'a [mypikpak_domain::drive::EntryId],
            _size: mypikpak_core::thumbnails::ThumbnailSize,
        ) -> mypikpak_core::drive::DriveFuture<
            'a,
            Vec<(
                mypikpak_domain::drive::EntryId,
                mypikpak_domain::settings::SecretText,
            )>,
        > {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn report_dead_link<'a>(
            &'a self,
            _account: &'a mypikpak_domain::session::AccountScope,
            _entry_id: &'a mypikpak_domain::drive::EntryId,
            _dead_url: &'a mypikpak_domain::settings::SecretText,
        ) -> mypikpak_core::drive::DriveFuture<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn thumbnail_bytes<'a>(
            &'a self,
            _account: &'a mypikpak_domain::session::AccountScope,
            _entry_id: &'a mypikpak_domain::drive::EntryId,
        ) -> mypikpak_core::drive::DriveFuture<'a, Vec<u8>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn clear_links(&self, _account: &mypikpak_domain::session::AccountScope) {
            self.clear_links_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let link_store = Arc::new(LinkStoreRecorder::default());
    let thumb_remote = Arc::new(LinkClearingRemote::default());
    let state = runtime.block_on(async {
        AppState::with_thumbnail_services(
            "dsp-f1-logout".into(),
            Some(Arc::new(mypikpak_provider_fake::auth::FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(mypikpak_provider_fake::drive::FakeDrive::new(
                mypikpak_provider_fake::drive::DriveScenario::Normal,
            )),
            Some(thumb_remote.clone()),
            None,
            Some(link_store.clone() as Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>),
        )
        .unwrap()
    });
    let (sid, account) = runtime.block_on(async {
        let sid = state
            .session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let account = state.session.committed_account(&sid).unwrap();
        state
            .display_store
            .set(
                &account,
                &FolderDisplayModeUpdate {
                    folder_key: "folder:docs".to_owned(),
                    sort_field: Some(SortField::Name),
                    sort_direction: Some(SortDirection::Asc),
                    pin_folders_top: None,
                    view_type: Some(ViewType::List),
                    order_setting_global: None,
                    view_setting_global: None,
                    updated_at_ms: 100,
                },
            )
            .unwrap();
        (sid, account)
    });
    assert_eq!(state.display_store.list(&account).unwrap().len(), 1);

    let app = mock_builder()
        .invoke_handler(export::builder::<MockRuntime>().invoke_handler())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    app.manage(state);
    let workspace = WebviewWindowBuilder::new(&app, "workspace", Default::default())
        .build()
        .unwrap();
    let response = tauri::test::get_ipc_response(
        &workspace,
        InvokeRequest {
            cmd: "session_logout".into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "http://tauri.localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(json!({ "input": { "expectedSessionId": sid } })),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .unwrap();
    let logged_out = match response {
        InvokeResponseBody::Json(body) => body == "null",
        InvokeResponseBody::Raw(_) => false,
    };
    assert!(logged_out, "session_logout must return Ok");

    let wired = app.state::<AppState>();
    assert!(
        wired.display_store.list(&account).unwrap().is_empty(),
        "logout must clear the account's display modes"
    );
    assert_eq!(
        link_store.cleared_accounts.lock().unwrap().as_slice(),
        std::slice::from_ref(&account),
        "THC-B12: session_logout must clear the account's persisted thumbnail links"
    );
    assert_eq!(
        thumb_remote
            .clear_links_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "THC-B12: session_logout must clear the provider's thumbnail links"
    );
}

#[test]
fn default_destination_uses_stored_directory_and_falls_back_when_removed() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let saved_dir = dir.path().join("SavedTarget");
        std::fs::create_dir_all(&saved_dir).unwrap();
        let db_store =
            Arc::new(SqliteTransferStore::open(&dir.path().join("dest.sqlite")).unwrap());
        let state = AppState::with_settings_and_default_directory(
            "settings-dest-ok".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: db_store as Arc<dyn PreferenceStore>,
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                cli_switch: None,
                notifications: None,
                wallpaper: None,
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            None,
            None,
            Some((dir.path().to_path_buf(), "FallbackRoot".to_owned())),
        )
        .unwrap();

        let projection = state.session.restore_or_get_session().await.unwrap();
        let sid = projection.session.unwrap().session_id;

        let grant =
            state.issue_destination("workspace", &sid, saved_dir.clone(), "SavedTarget".into());
        let saved = state
            .settings
            .update(
                &sid,
                PreferenceKey::DownloadDefaultDirectory,
                mypikpak_domain::settings::PreferenceValue::Directory(
                    mypikpak_domain::settings::DirectoryValue {
                        grant_id: Some(grant),
                        label: "SavedTarget".into(),
                    },
                ),
            )
            .await
            .unwrap();
        assert_eq!(saved, SettingsApplyStatus::Applied);

        let (resolved_path, resolved_label, fell_back) =
            state.default_destination(&sid).await.unwrap();
        assert_eq!(resolved_path, saved_dir);
        assert_eq!(resolved_label, "SavedTarget");
        assert!(!fell_back);
        let issued_grant =
            state.issue_destination("workspace", &sid, resolved_path, resolved_label);
        assert_eq!(
            state
                .resolve_destination(&issued_grant, "workspace", &sid)
                .unwrap()
                .path
                .0,
            saved_dir.to_string_lossy()
        );

        std::fs::remove_dir_all(&saved_dir).unwrap();
        let (fb_path, fb_label, fb_flag) = state.default_destination(&sid).await.unwrap();
        assert_eq!(fb_path, dir.path());
        assert_eq!(fb_label, "FallbackRoot");
        assert!(fb_flag);
    });
}
