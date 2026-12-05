use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize},
    },
};

use mypikpak_core::{
    account::{AccountRemote, SUMMARY_OPERATION},
    capability::{AdapterKind, CapabilityService, CatalogError},
    cloud::{
        CloudService,
        ports::{ArchiveRemote, CloudRemote},
    },
    drive::{
        DriveRemote, DriveService, FolderDisplayStore, InMemoryFolderDisplayStore,
        ThumbnailContentRemote,
    },
    playback::{STREAM_REFRESH_OPERATION, STREAM_RESOLVE_OPERATION, SUBTITLE_FETCH_OPERATION},
    search::SearchService,
    session::{AuthRemote, CredentialStore, LOGIN_OPERATION, SessionService},
    settings::{SettingsClock, UPDATE_OPERATION},
    share::{SHARE_OPERATIONS, ShareRemote, ShareService},
    thumbnails::{DEFAULT_THUMBNAIL_DISK_CAP_BYTES, ThumbnailCacheStore, ThumbnailService},
    transfers::{ENQUEUE_OPERATION, TransferService, UploadAssembly},
    trash::{TokenSource, TrashRemote, TrashService},
};
#[cfg(any(debug_assertions, feature = "dev-fake"))]
use mypikpak_provider_fake::auth::FakeAuth;

use super::{
    account::build_account_service,
    assemblies::{
        ARCHIVE_OPERATIONS, CLOUD_AND_TAR_OPERATIONS, CLOUD_OPERATIONS, CloudClockAdapter,
        DRIVE_OPERATIONS, DesktopUploads, SearchAssembly, TAR_OPERATIONS, TRASH_OPERATIONS,
        TransferAssembly, UPLOAD_OPERATIONS, gate_port,
    },
    notifications::NotificationBridge,
    search as search_wiring,
    settings::{
        DesktopSettingsClock, InMemoryPreferenceStore, SettingsAssembly, build_settings_service,
    },
    state::AppState,
    streams::WindowStreams,
};
use crate::platform::{
    notifications::WindowsNotificationPort,
    pickers::{CloudGrants, DestinationRegistry},
    upload_fs::NativeSources,
    wallpaper::WindowsWallpaperStore,
};

pub(super) const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");
/// M3 ships the limiter without a rate UI (M7); 0 means unlimited.
const DOWNLOAD_RATE_BYTES_PER_SEC: u64 = 0;

pub(super) struct ServiceAssemblies {
    pub(super) adapter_kind: AdapterKind,
    pub(super) trash: Option<Arc<dyn TrashRemote>>,
    pub(super) token_source: Option<TokenSource>,
    pub(super) share: Option<Arc<dyn ShareRemote>>,
    pub(super) uploads: Option<DesktopUploads>,
    pub(super) cloud: Option<Arc<dyn CloudRemote>>,
    pub(super) archive: Option<Arc<dyn ArchiveRemote>>,
    pub(super) search: SearchAssembly,
    pub(super) page_snapshots: Option<Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>>,
    pub(super) settings: SettingsAssembly,
    pub(super) wallpaper_store: Option<Arc<WindowsWallpaperStore>>,
    pub(super) account_remote: Option<Arc<dyn AccountRemote>>,
    pub(super) playback: super::playback::PlaybackAssembly,
    pub(super) display_store: Option<Arc<dyn FolderDisplayStore>>,
    pub(super) pin_store: Option<Arc<dyn mypikpak_core::drive::LocalPinStore>>,
    pub(super) collection_store: Option<Arc<dyn mypikpak_core::collections::CollectionStore>>,
    pub(super) thumbnail_remote: Option<Arc<dyn ThumbnailContentRemote>>,
    pub(super) thumbnail_data_dir: Option<PathBuf>,
}

impl AppState {
    pub fn with_share(
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        share: Option<Arc<dyn ShareRemote>>,
        token_source: TokenSource,
    ) -> Result<Self, CatalogError> {
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        let auth: Option<Arc<dyn AuthRemote>> = Some(Arc::new(FakeAuth::default()));
        #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
        let auth = None;
        Self::with_full_services(
            "share-test".into(),
            auth,
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            None,
            Some(token_source),
            share,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_session(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            None,
            TransferAssembly::disabled(),
            None,
            None,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_drive(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
    ) -> Result<Self, CatalogError> {
        Self::with_services(instance, remote, store, login_enabled, drive, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        trash: Option<Arc<dyn TrashRemote>>,
        token_source: Option<TokenSource>,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            TransferAssembly::disabled(),
            trash,
            token_source,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_transfers(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            None,
            None,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_upload_services(
        instance: String,
        remote: Arc<dyn AuthRemote>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        transfers: TransferAssembly,
        uploads: DesktopUploads,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(remote),
            store,
            true,
            Some(drive),
            transfers,
            None,
            None,
            None,
            Some(uploads),
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_cloud_services(
        instance: String,
        remote: Arc<dyn AuthRemote>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        transfers: TransferAssembly,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(remote),
            store,
            true,
            Some(drive),
            transfers,
            None,
            None,
            None,
            None,
            cloud,
            archive,
            SearchAssembly::disabled(),
        )
    }

    /// M7a assembly: drive facets plus the generation-based search service.
    pub fn with_search_services(
        instance: String,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        share: Option<Arc<dyn ShareRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        let auth: Option<Arc<dyn AuthRemote>> = Some(Arc::new(FakeAuth::default()));
        #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
        let auth = None;
        Self::with_full_services(
            instance,
            auth,
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            None,
            None,
            share,
            None,
            None,
            None,
            search,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_full_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        trash: Option<Arc<dyn TrashRemote>>,
        token_source: Option<TokenSource>,
        share: Option<Arc<dyn ShareRemote>>,
        uploads: Option<DesktopUploads>,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_all_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            ServiceAssemblies {
                adapter_kind: AdapterKind::Fake,
                trash,
                token_source,
                share,
                uploads,
                cloud,
                archive,
                search,
                page_snapshots: None,
                settings: SettingsAssembly {
                    store: Arc::new(InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    magnet_protocol: None,
                    notifications: Some(Arc::new(WindowsNotificationPort::new())),
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback: super::playback::PlaybackAssembly::disabled(None, None),
                display_store: None,
                pin_store: None,
                collection_store: None,
                thumbnail_remote: None,
                thumbnail_data_dir: None,
            },
        )
    }

    pub(super) fn with_all_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        services: ServiceAssemblies,
    ) -> Result<Self, CatalogError> {
        Self::with_all_services_with_catalog(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            services,
            CATALOG,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_all_services_with_catalog(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        services: ServiceAssemblies,
        catalog: &str,
    ) -> Result<Self, CatalogError> {
        let ServiceAssemblies {
            adapter_kind,
            trash,
            token_source,
            share,
            uploads,
            cloud,
            archive,
            mut search,
            page_snapshots,
            settings: mut settings_assembly,
            wallpaper_store,
            account_remote,
            mut playback,
            display_store,
            pin_store,
            collection_store,
            thumbnail_remote,
            thumbnail_data_dir,
        } = services;
        let display_store: Arc<dyn FolderDisplayStore> =
            display_store.unwrap_or_else(|| Arc::new(InMemoryFolderDisplayStore::default()));
        let viewer_windows =
            super::playback::default_viewer_windows(playback.viewer_windows.take());
        let mut wired = Vec::new();
        if login_enabled && remote.is_some() {
            wired.push((LOGIN_OPERATION, adapter_kind));
        }
        if drive.is_some() {
            wired.extend(DRIVE_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
        }
        if trash.is_some() {
            wired.extend(TRASH_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
        }
        if transfers.remote.is_some() {
            wired.push((ENQUEUE_OPERATION, adapter_kind));
        }
        if share.is_some() {
            wired.extend(SHARE_OPERATIONS.map(|operation| (operation, adapter_kind)));
        }
        if uploads.is_some() && transfers.store.is_some() && drive.is_some() {
            wired.extend(UPLOAD_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
        }
        if cloud.is_some() {
            wired.extend(CLOUD_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
        }
        if cloud.is_some() && transfers.ledger.is_some() {
            wired.extend(TAR_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
        }
        if archive.is_some() {
            wired.extend(ARCHIVE_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
        }
        if search.remote.is_some() {
            wired.push(("search.query", adapter_kind));
        }
        if settings_assembly.update_feed.is_some() {
            wired.push((UPDATE_OPERATION, adapter_kind));
        }
        if account_remote.is_some() {
            wired.push((SUMMARY_OPERATION, adapter_kind));
        }
        if playback.remote.is_some() {
            wired.push((STREAM_RESOLVE_OPERATION, adapter_kind));
            wired.push((STREAM_REFRESH_OPERATION, adapter_kind));
        }
        if playback.remote.is_some() && playback.subtitle_fetcher.is_some() {
            wired.push((SUBTITLE_FETCH_OPERATION, adapter_kind));
        }
        let capability = Arc::new(CapabilityService::new(catalog, &wired)?);
        let remote = gate_port(&capability, adapter_kind, remote, &[LOGIN_OPERATION]);
        let drive = gate_port(&capability, adapter_kind, drive, DRIVE_OPERATIONS);
        let trash = gate_port(&capability, adapter_kind, trash, TRASH_OPERATIONS);
        let transfer_remote = gate_port(
            &capability,
            adapter_kind,
            transfers.remote,
            &[ENQUEUE_OPERATION],
        );
        let share = gate_port(&capability, adapter_kind, share, &SHARE_OPERATIONS);
        let uploads = gate_port(&capability, adapter_kind, uploads, UPLOAD_OPERATIONS);
        let cloud = gate_port(&capability, adapter_kind, cloud, CLOUD_AND_TAR_OPERATIONS);
        let archive = gate_port(&capability, adapter_kind, archive, ARCHIVE_OPERATIONS);
        search.source = gate_port(&capability, adapter_kind, search.source, DRIVE_OPERATIONS);
        search.remote = gate_port(&capability, adapter_kind, search.remote, &["search.query"]);
        settings_assembly.update_feed = gate_port(
            &capability,
            adapter_kind,
            settings_assembly.update_feed,
            &[UPDATE_OPERATION],
        );
        let account_remote = gate_port(
            &capability,
            adapter_kind,
            account_remote,
            &[SUMMARY_OPERATION],
        );
        let stream_op = &[STREAM_RESOLVE_OPERATION];
        playback.remote = gate_port(
            &capability,
            adapter_kind,
            playback.remote,
            &[
                STREAM_RESOLVE_OPERATION,
                STREAM_REFRESH_OPERATION,
                SUBTITLE_FETCH_OPERATION,
            ],
        );
        playback.subtitle_fetcher = gate_port(
            &capability,
            adapter_kind,
            playback.subtitle_fetcher,
            &[SUBTITLE_FETCH_OPERATION],
        );
        playback.film_source =
            gate_port(&capability, adapter_kind, playback.film_source, stream_op);
        playback.media_content =
            gate_port(&capability, adapter_kind, playback.media_content, stream_op);
        let session = Arc::new(SessionService::new(
            instance,
            capability.clone(),
            remote,
            store,
        ));
        let account = build_account_service(capability.clone(), session.clone(), account_remote);
        let foreground_gate = Arc::new(mypikpak_core::drive::ForegroundActivityGate::default());
        let search_store_for_playback = search.store.clone();
        let duplicates_store = search.duplicates_store.clone();
        let search_service = Arc::new(
            SearchService::new(
                capability.clone(),
                session.clone(),
                search.source,
                search.store,
                search.remote,
                search.clock,
            )
            .with_display_store(display_store.clone())
            .with_foreground_gate(foreground_gate.clone()),
        );
        let (drive, trash) = search_wiring::observe_remotes(drive, trash, &search_service);
        let duplicate_service = match (duplicates_store, drive.clone()) {
            (Some(store), Some(remote)) => Some(Arc::new(
                mypikpak_core::duplicates::DuplicatesService::new(session.clone(), store, remote),
            )),
            _ => None,
        };
        let drive_service = Arc::new(
            DriveService::new(capability.clone(), session.clone(), drive)
                .with_foreground_gate(foreground_gate.clone()),
        );
        let upload_sources = Arc::new(NativeSources::new(
            uploads.as_ref().is_some_and(|upload| upload.source_change),
        ));
        let upload_assembly = uploads.as_ref().map(|upload| UploadAssembly {
            drive: drive_service.clone(),
            remote: upload.remote.clone(),
            source: upload_sources.clone(),
        });
        let transfer = TransferService::with_uploads(
            capability.clone(),
            session.clone(),
            transfer_remote,
            transfers.store,
            transfers.fs,
            transfers.clock.clone(),
            DOWNLOAD_RATE_BYTES_PER_SEC,
            upload_assembly,
        );
        let cloud = CloudService::new(
            capability.clone(),
            session.clone(),
            cloud,
            archive,
            transfers.ledger,
            Arc::new(CloudClockAdapter(transfers.clock.clone())),
        );
        let cloud_grants = Arc::new(CloudGrants::new(transfers.clock.clone()));
        let destinations = Arc::new(DestinationRegistry::new(transfers.clock));
        let token_source =
            token_source.unwrap_or_else(|| Arc::new(crate::platform::token::confirmation_token));
        let share_service = Arc::new(ShareService::new(
            capability.clone(),
            session.clone(),
            drive_service.clone(),
            share,
            token_source.clone(),
            Arc::new(crate::platform::clock::MonotonicClock::new()),
        ));
        let trash_service = TrashService::new(
            capability.clone(),
            session.clone(),
            drive_service.clone(),
            trash,
            token_source.clone(),
        );
        let default_directory = transfers.default_directory;
        let clipboard_magnet_enabled = Arc::new(AtomicBool::new(true));
        let clipboard_share_enabled = Arc::new(AtomicBool::new(true));
        let notification_port = settings_assembly
            .notifications
            .clone()
            .unwrap_or_else(|| Arc::new(WindowsNotificationPort::new()));
        let notifications = Arc::new(NotificationBridge::new(notification_port));
        let disk_cache = thumbnail_data_dir.map(|dir| {
            Arc::new(crate::platform::thumbnail_cache::DiskThumbnailCache::new(
                dir,
                DEFAULT_THUMBNAIL_DISK_CAP_BYTES,
            )) as Arc<dyn ThumbnailCacheStore>
        });
        let thumbnails = Arc::new(
            ThumbnailService::new(
                capability.clone(),
                session.clone(),
                thumbnail_remote,
                disk_cache,
            )
            .with_foreground_gate(foreground_gate.clone()),
        );
        let settings_clock: Arc<dyn SettingsClock> = Arc::new(DesktopSettingsClock);
        let (playback, play_history, feedback_hub, mpv_controller) =
            super::playback::build_playback_services(
                capability.clone(),
                session.clone(),
                token_source,
                viewer_windows.clone(),
                playback,
                Some(display_store.clone()),
                search_store_for_playback,
                thumbnails.clone(),
                foreground_gate,
                settings_assembly.store.clone(),
                settings_clock.clone(),
            );
        let settings = build_settings_service(
            capability.clone(),
            session.clone(),
            transfer.clone(),
            search_service.clone(),
            thumbnails.clone(),
            destinations.clone(),
            default_directory,
            clipboard_magnet_enabled.clone(),
            clipboard_share_enabled.clone(),
            notifications.clone(),
            settings_assembly,
            settings_clock,
        );
        Ok(Self {
            collections: collection_store.map(|store| {
                Arc::new(mypikpak_core::collections::CollectionService::new(
                    session.clone(),
                    store,
                ))
            }),
            pins: pin_store.map(|store| {
                Arc::new(mypikpak_core::drive::LocalPinService::new(
                    session.clone(),
                    store,
                ))
            }),
            drive: drive_service,
            display_store,
            search: search_service,
            duplicates: duplicate_service,
            page_snapshots,
            trash: trash_service,
            share: share_service,
            clipboard_magnet_enabled,
            clipboard_magnet_throttle: Mutex::new(mypikpak_core::clipboard::FocusThrottle::new(
                mypikpak_core::clipboard::FOCUS_READ_INTERVAL_MS,
            )),
            clipboard_share_enabled,
            clipboard_share_throttle: Mutex::new(mypikpak_core::clipboard::FocusThrottle::new(
                mypikpak_core::clipboard::FOCUS_READ_INTERVAL_MS,
            )),
            clipboard_share_source: Mutex::new(None),
            pending_external_magnets: Mutex::new(VecDeque::new()),
            clipboard_fail_once: AtomicBool::new(false),
            session,
            account,
            capability,
            capability_reads: AtomicUsize::new(0),
            streams: WindowStreams::default(),
            transfer,
            cloud,
            cloud_grants,
            destinations,
            picker: transfers.picker,
            settings,
            notifications,
            wallpaper_store,
            upload_sources,
            upload_picker: uploads.map(|upload| upload.picker),
            close_guard: Mutex::new(mypikpak_core::desktop_policy::CloseGuard::default()),
            playback,
            play_history,
            media_handles: Arc::new(super::media_handles::MediaHandleRegistry::default()),
            thumbnails,
            thumbnail_handles: Arc::new(
                super::thumbnail_handles::ThumbnailHandleRegistry::default(),
            ),
            preview_images: None,
            feedback_hub,
            viewer_windows,
            mpv_controller,
            viewer_window_seq: Default::default(),
            workspace_open_seq: Default::default(),
            startup: Default::default(),
            post_logout: None,
        })
    }
}
