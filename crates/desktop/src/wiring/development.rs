use mypikpak_core::sync::lock;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

use mypikpak_core::{
    capability::CatalogError,
    search::SearchClock,
    transfers::ports::{Clock, TransferFileSystem},
    trash::TokenSource,
};
use mypikpak_domain::{
    error::DomainError,
    settings::{LoginItemOutcome, UpdateCheckResult},
};
use mypikpak_provider_fake::{
    account::{FakeAccountRemote, FakeAccountScenario},
    auth::{Account, FakeAuth},
    cloud::{ArchiveScenario, CloudScenario, FakeArchive, FakeCloud},
    drive::{DriveScenario, FakeDrive},
    playback::{FakePlayback, PlaybackScenario},
    search::{FakeSearchSource, SearchScenario},
    settings::{
        FakeCliSwitchPort, FakeLoginItemPort, FakeMagnetProtocolPort, FakeNotificationPort,
        FakeProxyConsumer, FakeProxyTester, FakeUpdateFeed,
    },
    share::{FakeShare, ShareScenario},
    transfers::{FakeTransfer, FakeUpload, TransferScenario, UploadScenario},
    trash::{FakeTrash, TrashScenario},
};
use tauri::{Manager, Runtime};

use super::{
    assemblies::{DesktopUploads, SearchAssembly, SearchClockAdapter, TransferAssembly},
    settings::{SettingsAssembly, UnavailablePreferenceStore},
    setup::{STAGING_DIR, open_transfer_store},
    state::AppState,
};
use crate::platform::{
    clock::MonotonicClock,
    credentials::{FakeCredentialStore, StoreStep},
    pickers::DirectoryPicker,
    secrets::InMemorySecretStore,
    wallpaper::{WindowsWallpaperStore, make_windows_wallpaper_picker},
};

pub(super) fn development_state<R: Runtime>(
    instance: String,
    data_dir: &Path,
    handle: &tauri::AppHandle<R>,
    boot_proxy: mypikpak_domain::settings::ProxyConfig,
) -> Result<AppState, CatalogError> {
    // P02 debug gate: `MYPIKPAK_REAL_PORTS=1` assembles the real PikPak
    // provider over the LIVE-verified auth/transport path instead of the fake
    // assembly. Debug-only (release never reaches here; setup() gates the fake
    // path by compile-time cfg). Kept inside development.rs so setup() stays a
    // pure compile-time dispatch (release-has-no-fake scan) and only setup.rs
    // calls production_state (assembly-has-no-runtime-switch scan); this path
    // builds the same state via production_host_services + build_pikpak_state.
    #[cfg(debug_assertions)]
    if std::env::var("MYPIKPAK_REAL_PORTS").as_deref() == Ok("1") {
        let identity =
            super::identity_source::resolve_identity(data_dir).map_err(|_| CatalogError)?;
        let real = super::pikpak_real::real_ports(handle, data_dir, identity, boot_proxy.clone())
            .map_err(|_| CatalogError)?;
        let mut host = super::setup::production_host_services(data_dir, handle);
        host.mpv_proxy_option = Some(real.mpv_proxy_option.clone());
        let scrape = super::proxy::scrape_client(&real.rule).map_err(|_| CatalogError)?;
        super::proxy::install(
            &mut host.settings,
            real.planes,
            scrape.clone(),
            real.drive_host,
            real.mpv_proxy_option,
        );
        let mut state = super::pikpak::build_pikpak_state(instance, host, real.ports)?;
        super::library::install_production_scrape(&mut state, handle, data_dir, &scrape);
        return Ok(state);
    }
    let scenario = std::env::var("MYPIKPAK_FAKE_SCENARIO").unwrap_or_default();
    let seed = match scenario.as_str() {
        "restore" | "restore-logout-double-failure" | "restore-logout-marker" => {
            Some(Account::A.credential())
        }
        _ => None,
    };
    let store = Arc::new(FakeCredentialStore::new(seed));
    if matches!(
        scenario.as_str(),
        "restore-logout-double-failure" | "restore-logout-marker"
    ) {
        store.fail_next(StoreStep::Clear);
    }
    if scenario == "restore-logout-double-failure" {
        store.fail_next(StoreStep::WriteRevocation);
    }
    let auth = Arc::new(FakeAuth::with_browser_return(|| {
        // Gives the development window a chance to exercise cancel with synthetic authorization.
        Box::pin(async {
            mypikpak_core::retry::sleep_ms(crate::limits::DEVELOPMENT_AUTH_DELAY_MS).await
        })
    }));
    if scenario == "lgn-qr-denied" {
        // R12 repro: the QR attempt settles with access_denied after one pending poll.
        auth.fail_next_device_poll(DomainError::AuthDenied);
    }
    if scenario == "lgn-qr-scanned" {
        auth.next_device_poll_scanned();
        auth.next_device_poll_scanned();
    }
    let drive_scenario = match scenario.as_str() {
        "drive-append-fail-once" => DriveScenario::AppendFailOnce,
        "drive-duplicate-cursor" => DriveScenario::DuplicateCursor,
        "drive-name-conflict" => DriveScenario::WriteNameConflict,
        "drive-partial-fail" => DriveScenario::WritePartialFail,
        "duplicates" | "search-duplicates" => DriveScenario::DuplicateGroups,
        "drive-timeout-unknown" => DriveScenario::WriteTimeoutUnknown,
        "facet-empty" => DriveScenario::FacetEmpty,
        "facet-duplicate-cursor" => DriveScenario::FacetDuplicateCursor,
        _ => DriveScenario::Normal,
    };
    let transfer_scenario = match scenario.as_str() {
        "transfer-slow" => TransferScenario::Slow,
        "transfer-link-expire" => TransferScenario::LinkExpiredOnce,
        "transfer-midstream-fail" => TransferScenario::MidStreamFailOnce,
        "transfer-429" => TransferScenario::RateLimitedOnce,
        "transfer-partial" => TransferScenario::FolderPartial,
        _ => TransferScenario::Normal,
    };
    let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
    let fake = Arc::new(FakeTransfer::new(transfer_scenario, clock.clone()));
    // Debug-only default destination override for isolated smoke runs.
    let default_directory = std::env::var("MYPIKPAK_FAKE_DOWNLOAD_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            let path = PathBuf::from(value);
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "下载".into());
            (path, label)
        });
    #[cfg(windows)]
    let (fs, picker): (Arc<dyn TransferFileSystem>, Arc<dyn DirectoryPicker>) = {
        use crate::platform::{
            pickers::WindowsDirectoryPicker,
            transfer_fs::{ShellRevealer, WindowsTransferFs},
        };
        (
            Arc::new(WindowsTransferFs::new(
                data_dir.join(STAGING_DIR),
                Arc::new(ShellRevealer),
            )),
            Arc::new(WindowsDirectoryPicker::new(handle.clone())),
        )
    };
    #[cfg(not(windows))]
    let (fs, picker): (Arc<dyn TransferFileSystem>, Arc<dyn DirectoryPicker>) = {
        use crate::platform::{
            pickers::{FakeDirectoryPicker, FakePick},
            transfer_fs::DisabledFs,
        };
        let _ = handle;
        (
            Arc::new(DisabledFs),
            Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
        )
    };
    let trash_scenario = match scenario.as_str() {
        "trash-two-pages" => TrashScenario::TrashTwoPagesSeven,
        "trash-parent-missing" => TrashScenario::TrashRestoreParentMissing,
        "trash-scope-change" => TrashScenario::TrashScopeMutatesDuringConfirm,
        _ => TrashScenario::Normal,
    };
    let tree = FakeDrive::new_shared_tree_for(drive_scenario);
    let share_scenario = match scenario.as_str() {
        "share-password-required" => ShareScenario::CreateWithPasscode,
        "share-expired" => ShareScenario::UpdateRejectedOnExpired,
        "share-revoked" => ShareScenario::RevokeOk,
        "share-timeout-unknown" => ShareScenario::CreateTimeoutUnknown,
        "share-create-ok" => ShareScenario::CreateOk,
        _ => ShareScenario::ListMixedStatuses,
    };
    let upload_scenario =
        UploadScenario::parse(scenario.strip_prefix("upload-").unwrap_or_default());
    #[cfg(windows)]
    let uploads = {
        let handle = handle.clone();
        Some(DesktopUploads {
            remote: Arc::new(FakeUpload::new(tree.clone(), upload_scenario)),
            picker: Arc::new(move |folder| {
                let handle = handle.clone();
                Box::pin(async move {
                    let window = handle
                        .get_webview_window("workspace")
                        .ok_or(DomainError::SourceUnreadable)?;
                    crate::platform::pickers::pick_upload_paths(&window, folder).await
                })
            }),
            source_change: upload_scenario == UploadScenario::SourceChangedBeforePart,
        })
    };
    #[cfg(not(windows))]
    let uploads = {
        let _ = (upload_scenario, FakeUpload::new);
        None
    };
    let token_source: TokenSource = Arc::new(crate::platform::token::confirmation_token);
    let cloud_scenario = CloudScenario::parse(scenario.strip_prefix("cloud-").unwrap_or_default());
    let archive_scenario =
        ArchiveScenario::parse(scenario.strip_prefix("archive-").unwrap_or_default());
    let search_scenario = SearchScenario::parse(&scenario);
    let search_clock: Arc<dyn SearchClock> = Arc::new(SearchClockAdapter(clock.clone()));
    let search_source = if scenario == "col3-cinema" {
        FakeSearchSource::for_drive_tree(&lock(&tree), search_clock.clone())
    } else {
        FakeSearchSource::new(search_scenario, Some(search_clock.clone()))
    };
    let stored = open_transfer_store(data_dir);
    let wallpaper_store = Arc::new(WindowsWallpaperStore::new(
        data_dir.to_path_buf(),
        make_windows_wallpaper_picker(handle.clone()),
    ));
    let login_item = Arc::new(FakeLoginItemPort::default());
    let magnet_protocol = Arc::new(FakeMagnetProtocolPort::default());
    let cli_switch = Arc::new(FakeCliSwitchPort::default());
    if scenario == "settings-os-denied" {
        login_item.set_outcome(LoginItemOutcome::Denied);
        magnet_protocol.set_outcome(LoginItemOutcome::Denied);
        cli_switch.set_fail(true);
    }
    let proxy_tester = Arc::new(FakeProxyTester::default());
    if scenario == "proxy-test-fail" {
        proxy_tester.set_result(Err("proxy_test_failed".to_owned()));
    }
    let proxy_consumer = Arc::new(FakeProxyConsumer::default());
    let update_feed = Arc::new(FakeUpdateFeed::default());
    match scenario.as_str() {
        "update-none" => update_feed.set_result(Ok(UpdateCheckResult::UpToDate)),
        "update-available" => update_feed.set_result(Ok(UpdateCheckResult::Available {
            version: "9.9.9".to_owned(),
            notes: Some("Synthetic update".to_owned()),
        })),
        "update-timeout" => update_feed.set_result(Err(DomainError::NetworkFailed)),
        _ => {}
    }
    let account_remote = Arc::new(FakeAccountRemote::default());
    if scenario == "account-unavailable" {
        account_remote.set_scenario("acc-a", FakeAccountScenario::Unavailable);
    } else if scenario == "account-partial" {
        account_remote.set_scenario("acc-a", FakeAccountScenario::PartlyMissing);
    }
    let pref_store = stored
        .as_ref()
        .map(|(_, _, _, prefs, _, _, _, _, _, _, _, _)| prefs.clone())
        .unwrap_or_else(|| Arc::new(UnavailablePreferenceStore));
    let display_store = stored
        .as_ref()
        .map(|(_, _, _, _, display, _, _, _, _, _, _, _)| display.clone());
    let pin_store = stored
        .as_ref()
        .map(|(_, _, _, _, _, pins, _, _, _, _, _, _)| pins.clone());
    let collection_store = stored
        .as_ref()
        .map(|(_, _, _, _, _, _, collections, _, _, _, _, _)| collections.clone());
    let library_store = stored.as_ref().map(|stores| stores.11.clone());
    let subtitle_choice_store = stored
        .as_ref()
        .map(|(_, _, _, _, _, _, _, _, _, choices, _, _)| choices.clone());
    let viewer_windows: Arc<dyn crate::windows::viewer::ViewerWindows> = Arc::new(
        crate::windows::viewer::TauriViewerWindows::new(handle.clone()),
    );
    #[cfg(debug_assertions)]
    let fake_media_file = std::env::var_os("MYPIKPAK_FAKE_MEDIA_FILE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.to_string_lossy().into_owned());
    #[cfg(not(debug_assertions))]
    let fake_media_file: Option<String> = None;

    let playback_assembly = if let Some(media_file) = fake_media_file {
        struct FakeGrantResolverAdapter(mypikpak_provider_fake::playback::FakeMediaResolver);
        impl crate::platform::mpv::GrantResolver for FakeGrantResolverAdapter {
            fn resolve(
                &self,
                account: &str,
                grant: &mypikpak_domain::playback::StreamGrant,
            ) -> Result<crate::platform::mpv::SecretText, DomainError> {
                let path = self.0.resolve(account, grant)?;
                Ok(crate::platform::mpv::SecretText::new(path))
            }
        }
        let fake_playback = Arc::new(FakePlayback::with_drive_tree(
            PlaybackScenario::ImageOk,
            tree.clone(),
        ));
        let resolver = Arc::new(FakeGrantResolverAdapter(
            mypikpak_provider_fake::playback::FakeMediaResolver::new(media_file),
        ));
        super::playback::PlaybackAssembly {
            remote: Some(fake_playback.clone()),
            history_remote: Some(fake_playback.clone()),
            film_source: Some(fake_playback.clone()),
            controller: None,
            media_content: Some(fake_playback.clone()),
            subtitle_choice_store: subtitle_choice_store.clone(),
            opener: Some(fake_playback.clone()),
            host_sink: None,
            viewer_windows: Some(viewer_windows),
            subtitle_picker: Some(fake_playback.clone()),
            subtitle_fetcher: Some(fake_playback.clone()),
            external_launcher: Some(fake_playback),
            grant_resolver: Some(resolver),
            allow_file_in_debug: true,
            controller_events: None,
            proxy_option: None,
        }
    } else if scenario.starts_with("playback-") {
        let playback_scenario = match scenario.as_str() {
            "playback-image-fail" => PlaybackScenario::ImageLoadFailOnce,
            "playback-single-item" => PlaybackScenario::ImageSingleItem,
            "playback-resume" => PlaybackScenario::ResumeAvailable,
            "playback-subtitle-empty" => PlaybackScenario::ServerSubtitleEmpty,
            "playback-subtitle-error" => PlaybackScenario::ServerSubtitleError,
            "playback-subtitle-auto" => PlaybackScenario::SubtitleAuto,
            "playback-history-both" => PlaybackScenario::HistorySeededBothStatuses,
            _ => PlaybackScenario::ImageOk,
        };
        let fake_playback = Arc::new(FakePlayback::with_drive_tree(
            playback_scenario,
            tree.clone(),
        ));
        // M8-R98b F2: the fake behaves like mpv — its synthetic
        // first-restart events reach core through the same pump.
        let (restart_tx, restart_rx) = tokio::sync::mpsc::unbounded_channel();
        fake_playback.set_event_sink(restart_tx);
        super::playback::PlaybackAssembly {
            remote: Some(fake_playback.clone()),
            history_remote: Some(fake_playback.clone()),
            film_source: Some(fake_playback.clone()),
            controller: Some(fake_playback.clone()),
            controller_events: Some(restart_rx),
            media_content: Some(fake_playback.clone()),
            subtitle_choice_store: subtitle_choice_store.clone(),
            opener: Some(fake_playback.clone()),
            host_sink: None,
            viewer_windows: Some(viewer_windows),
            subtitle_picker: Some(fake_playback.clone()),
            subtitle_fetcher: Some(fake_playback.clone()),
            external_launcher: Some(fake_playback),
            grant_resolver: None,
            allow_file_in_debug: false,
            proxy_option: None,
        }
    } else {
        super::playback::PlaybackAssembly::disabled(Some(viewer_windows))
    };
    let fake_drive = Arc::new(FakeDrive::with_tree(tree.clone(), drive_scenario));
    let page_snapshots = stored
        .as_ref()
        .map(|(_, _, _, _, _, _, _, snapshots, _, _, _, _)| snapshots.clone());
    let mut state = AppState::with_all_services(
        instance,
        Some(auth),
        store,
        true,
        Some(fake_drive.clone()),
        TransferAssembly {
            remote: Some(fake),
            store: stored
                .as_ref()
                .map(|(store, _, _, _, _, _, _, _, _, _, _, _)| store.clone()),
            ledger: stored
                .as_ref()
                .map(|(_, ledger, _, _, _, _, _, _, _, _, _, _)| ledger.clone()),
            fs,
            clock,
            picker,
            default_directory,
        },
        super::assembly::ServiceAssemblies {
            adapter_kind: mypikpak_core::capability::AdapterKind::Fake,
            trash: Some(Arc::new(FakeTrash::with_tree(tree.clone(), trash_scenario))),
            token_source: Some(token_source),
            share: Some(Arc::new(FakeShare::with_tree(tree.clone(), share_scenario))),
            uploads,
            cloud: Some(Arc::new(FakeCloud::with_tree(tree.clone(), cloud_scenario))),
            archive: Some(Arc::new(FakeArchive::new(archive_scenario))),
            search: SearchAssembly {
                source: Some(Arc::new(search_source)),
                store: stored
                    .as_ref()
                    .map(|(_, _, search, _, _, _, _, _, _, _, _, _)| search.clone()),
                duplicates_store: stored
                    .as_ref()
                    .map(|(_, _, _, _, _, _, _, _, duplicates, _, _, _)| duplicates.clone()),
                // 服务端搜索仅在 P01 `PK-SEARCH` 证据后接入（M7-D01）：即使 debug
                // 装配也不注入 remote，普通搜索始终走本地已激活代。
                remote: None,
                clock: search_clock,
            },
            page_snapshots,
            settings: SettingsAssembly {
                store: pref_store,
                secrets: Some(Arc::new(InMemorySecretStore::default())),
                login_item: Some(login_item),
                magnet_protocol: Some(magnet_protocol),
                cli_switch: Some(cli_switch),
                notifications: Some(Arc::new(FakeNotificationPort::default())),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: Some(proxy_tester),
                proxy_consumer: Some(proxy_consumer),
                update_feed: Some(update_feed),
            },
            wallpaper_store: Some(wallpaper_store),
            account_remote: Some(account_remote),
            playback: playback_assembly,
            display_store,
            pin_store,
            collection_store,
            library_store,
            thumbnail_remote: Some(fake_drive),
            // THL wiring (TL-PR-5): the fake assembly keeps links in memory.
            thumbnail_link_store: None,
            thumbnail_data_dir: Some(data_dir.to_path_buf()),
        },
    )?;
    let door = Arc::new(mypikpak_scrape::javdb::door::JavDbDoor::new(Arc::new(
        MonotonicClock::new(),
    )));
    let queue = super::library::queue(
        Arc::new(OfflineHttp),
        Arc::new(mypikpak_provider_fake::FakeScrapeSource::NoCover),
        None,
        door.clone(),
    );
    let photos: Arc<dyn mypikpak_core::library::ports::PhotoSources> =
        if scenario == "actor-photos-closed" {
            Arc::new(mypikpak_provider_fake::photos::FakePhotoSources::with_closed_door(true))
        } else {
            Arc::new(mypikpak_provider_fake::photos::FakePhotoSources::new())
        };
    state.install_scrape(data_dir, queue, photos);
    state.install_link_preview(Arc::new(DevLinkPreview));
    state
        .clipboard_fail_once
        .store(scenario == "share-password-required", Ordering::Relaxed);
    Ok(state)
}

struct OfflineHttp;
impl mypikpak_core::library::ports::ScrapeHttp for OfflineHttp {
    fn send(
        &self,
        _: mypikpak_core::library::ports::HttpRequest,
    ) -> mypikpak_core::library::ports::LibraryFuture<'_, mypikpak_core::library::ports::HttpResponse>
    {
        Box::pin(async { Err(mypikpak_domain::error::DomainError::NetworkFailed) })
    }
}

/// CLD-PV (R11, dev-fake only): a deterministic preview so a development build
/// can show the cover card without any third-party request.
struct DevLinkPreview;

/// 1×1 transparent PNG; the data URL path only needs a real magic + MIME.
const DEV_COVER_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

impl mypikpak_core::cloud::LinkPreviewSource for DevLinkPreview {
    fn preview(
        &self,
        _link: &str,
    ) -> mypikpak_core::cloud::ports::CloudFuture<'_, Option<mypikpak_core::cloud::RawLinkPreview>>
    {
        Box::pin(async move {
            Ok(Some(mypikpak_core::cloud::RawLinkPreview {
                name: "开发预览示例.mkv".into(),
                size_bytes: Some(1_073_741_824),
                file_count: Some(3),
                is_folder: true,
                cover: Some(mypikpak_core::cloud::PreviewCover {
                    mime: "image/png",
                    bytes: DEV_COVER_PNG.into(),
                }),
            }))
        })
    }
}
