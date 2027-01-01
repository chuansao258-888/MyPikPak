use super::super::{
    account::build_account_service,
    assemblies::{CloudClockAdapter, TransferAssembly},
    notifications::NotificationBridge,
    search as search_wiring,
    settings::{DesktopSettingsClock, build_settings_service},
    state::AppState,
    streams::WindowStreams,
};
use super::*;
use crate::limits::TRANSFER_DOWNLOAD_RATE_BYTES_PER_SEC;
use crate::platform::{
    notifications::WindowsNotificationPort,
    pickers::{CloudGrants, DestinationRegistry},
    upload_fs::NativeSources,
};
use mypikpak_core::{
    capability::{AdapterKind, CatalogError},
    cloud::CloudService,
    drive::{DriveRemote, DriveService, FolderDisplayStore, InMemoryFolderDisplayStore},
    search::SearchService,
    session::{AuthRemote, CredentialStore, SessionService},
    settings::SettingsClock,
    share::ShareService,
    tasks::WithTasks,
    thumbnails::{
        DEFAULT_THUMBNAIL_DISK_CAP_BYTES, ThumbnailCacheStore, ThumbnailOriginalFallback,
        ThumbnailService,
    },
    transfers::{TransferService, UploadAssembly, UploadCompletionSlot},
    trash::TrashService,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize},
    },
};
impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::wiring) fn with_all_services_with_catalog(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        services: ServiceAssemblies,
        catalog: &str,
    ) -> Result<Self, CatalogError> {
        let GatedAssembly {
            capability,
            remote,
            drive,
            transfers,
            services,
        } = gate_services(login_enabled, remote, drive, transfers, services, catalog)?;
        let ServiceAssemblies {
            adapter_kind,
            trash,
            token_source,
            share,
            uploads,
            cloud,
            archive,
            search,
            page_snapshots,
            settings: settings_assembly,
            wallpaper_store,
            account_remote,
            mut playback,
            display_store,
            pin_store,
            collection_store,
            library_store,
            thumbnail_remote,
            thumbnail_link_store,
            thumbnail_data_dir,
            subtitle_ai,
        } = services;
        let display_store: Arc<dyn FolderDisplayStore> =
            display_store.unwrap_or_else(|| Arc::new(InMemoryFolderDisplayStore::default()));
        let viewer_windows =
            super::super::playback::default_viewer_windows(playback.viewer_windows.take());
        let tasks = super::super::registry().clone();
        let session = Arc::new(
            SessionService::new(instance, capability.clone(), remote, store)
                .with_tasks(tasks.clone()),
        );
        let account = build_account_service(capability.clone(), session.clone(), account_remote);
        let foreground_gate = Arc::new(mypikpak_core::drive::ForegroundActivityGate::default());
        let search_store_for_playback = search.store.clone();
        let duplicates_store = search.duplicates_store.clone();
        let mut search = SearchService::new(
            capability.clone(),
            session.clone(),
            search.source,
            search.store,
            search.remote,
            search.clock,
        )
        .with_tasks(tasks.clone());
        let library_sync_notifier = super::super::library_sync::shared_notifier();
        let library_sync_queue = library_store
            .as_ref()
            .map(|store| {
                mypikpak_core::library::LibrarySyncQueue::with_tasks(
                    store.clone(),
                    library_sync_notifier.clone(),
                    tasks.clone(),
                )
                .map_err(|_| CatalogError)
            })
            .transpose()?;
        if let Some(queue) = library_sync_queue.clone() {
            search = search.with_index_change_observer(queue);
        }
        let search_service = Arc::new(
            search
                .with_display_store(display_store.clone())
                .with_foreground_gate(foreground_gate.clone())
                // BRW-B19b: reconcile / L3 debug lines go to the rolling log.
                .with_diag(Arc::new(|line| {
                    crate::wiring::log_search_line(&line);
                })),
        );
        let (drive, trash, observed_drive) =
            search_wiring::observe_remotes(drive, trash, &search_service);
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
        // TRF-U06 (UPL-PR-2): one completion slot for the assembly, kept on
        // AppState so the session commit loop can re-point it.
        let upload_completion = Arc::new(UploadCompletionSlot::new());
        let upload_assembly = uploads.as_ref().map(|upload| UploadAssembly {
            drive: drive_service.clone(),
            remote: upload.remote.clone(),
            source: upload_sources.clone(),
            completion: upload_completion.clone(),
            cloud: cloud.clone(),
            trash: trash.clone(),
        });
        let transfer = TransferService::with_uploads_and_tasks(
            tasks.clone(),
            capability.clone(),
            session.clone(),
            transfers.remote,
            transfers.store,
            transfers.fs,
            transfers.clock.clone(),
            TRANSFER_DOWNLOAD_RATE_BYTES_PER_SEC,
            upload_assembly,
            // TRF-D06: a supervised worker panic is recorded as one fixed-shape
            // warn line (no path, entry or link).
            Some(Arc::new(|line| {
                crate::platform::diag::log_event(
                    crate::platform::diag::LogLevel::Warn,
                    "transfer",
                    &crate::platform::diag::DiagEvent {
                        op: "transfer.diag",
                        code: "warn",
                        elapsed_ms: None,
                        fields: &[("line", line.as_str())],
                    },
                )
            })),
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
        let destinations = Arc::new(DestinationRegistry::new(transfers.clock.clone()));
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
        let trash_service = Arc::new(TrashService::new(
            capability.clone(),
            session.clone(),
            drive_service.clone(),
            trash,
            token_source.clone(),
        ));
        let default_directory = transfers.default_directory;
        let clipboard_magnet_enabled = Arc::new(AtomicBool::new(true));
        let clipboard_share_enabled = Arc::new(AtomicBool::new(true));
        let link_preview_enabled = Arc::new(AtomicBool::new(true));
        let notification_port = settings_assembly
            .notifications
            .clone()
            .unwrap_or_else(|| Arc::new(WindowsNotificationPort::new()));
        let notifications = Arc::new(NotificationBridge::new(notification_port));
        let disk_cache = thumbnail_data_dir.clone().map(|dir| {
            Arc::new(crate::platform::thumbnail_cache::DiskThumbnailCache::new(
                dir,
                DEFAULT_THUMBNAIL_DISK_CAP_BYTES,
            )) as Arc<dyn ThumbnailCacheStore>
        });
        // THC-B19: only the real provider assembly can read an original, so the
        // fake/dev assemblies keep an unreadable rendition an error.
        let original_fallback: Option<Arc<dyn ThumbnailOriginalFallback>> = match (
            adapter_kind,
            search_store_for_playback.as_ref(),
            playback.media_content.as_ref(),
        ) {
            (AdapterKind::Real, Some(store), Some(content)) => Some(Arc::new(
                crate::wiring::thumbnail_fallback::SearchGatedOriginalFallback::new(
                    store.clone(),
                    content.clone(),
                ),
            )),
            _ => None,
        };
        let thumbnails = Arc::new(
            ThumbnailService::new(
                capability.clone(),
                session.clone(),
                thumbnail_remote,
                disk_cache,
            )
            .with_foreground_gate(foreground_gate.clone())
            // THC-B12: lets clear_account (THC-B07) and logout drop the rows.
            .with_link_store(thumbnail_link_store)
            .with_original_fallback(original_fallback)
            // DIAG-2 / QR-D3: thumbnail lines are WARN only for a real failure.
            .with_diag(Arc::new(|line| {
                let level = crate::wiring::thumb_line_level(&line);
                crate::platform::diag::log_event(
                    level,
                    "thumb",
                    &crate::platform::diag::DiagEvent {
                        op: "thumb.diag",
                        code: "ok",
                        elapsed_ms: None,
                        fields: &[("line", line.as_str())],
                    },
                )
            })),
        );
        let settings_clock: Arc<dyn SettingsClock> = Arc::new(DesktopSettingsClock);
        let wallpaper_source: Option<Arc<dyn mypikpak_core::settings::WallpaperSource>> = match (
            search_store_for_playback.as_ref(),
            playback.media_content.as_ref(),
        ) {
            (Some(store), Some(content)) => Some(Arc::new(
                crate::wiring::wallpaper_source::DesktopWallpaperSource::new(
                    store.clone(),
                    content.clone(),
                ),
            )),
            _ => None,
        };
        let nfo_reader = playback
            .media_content
            .clone()
            .map(|media| Arc::new(mypikpak_core::library::nfo_read::MediaNfoReader(media)));
        let feedback_hub = Arc::new(super::super::playback::WorkspaceFeedbackHub::default());
        let late_upload = subtitle_ai
            .as_ref()
            .and_then(|assembly| assembly.late_upload.clone());
        let real_parts = subtitle_ai.map(|assembly| super::super::subtitle_ai::SubtitleAiParts {
            session: session.clone(),
            upload: assembly.upload,
            runs: assembly.runs,
            data_folder: assembly.data_folder,
            proxy: assembly.proxy,
            hub: feedback_hub.clone(),
            tasks: tasks.clone(),
            sound: assembly.sound,
        });
        let mut subtitle_runtime = super::super::subtitle_ai::runtime_for_state(
            adapter_kind == AdapterKind::Real,
            real_parts,
            session.clone(),
            feedback_hub.clone(),
            tasks.clone(),
        )
        .map_err(|_| CatalogError)?;
        subtitle_runtime.late_upload = late_upload;
        let observer: Arc<dyn mypikpak_core::playback::PlaybackObserver> = Arc::new(
            super::super::subtitle_ai::view::PlayerSubtitleObserver::new(
                subtitle_runtime.view.clone(),
                subtitle_runtime.service.clone(),
            ),
        );
        let (playback, play_history, feedback_hub, mpv_controller) =
            super::super::playback::build_playback_services(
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
                feedback_hub,
                observer,
            );
        subtitle_runtime.view.attach_playback(&playback);
        playback.set_ai_subtitles(subtitle_runtime.service.clone());
        let organize_cloud: Arc<dyn mypikpak_core::library::organize::OrganizeCloud> =
            Arc::new(crate::wiring::library::organize::CloudOrganize::new(
                drive_service.clone(),
                trash_service.clone(),
                observed_drive.clone(),
            ));
        let library = library_store.map(|store| {
            let service = Arc::new(mypikpak_core::library::LibraryService::new(
                session.clone(),
                store,
            ));
            if let Some(queue) = library_sync_queue.clone() {
                service.attach_sync_queue(queue);
            }
            service.attach_organize_cloud(organize_cloud.clone());
            service
        });
        if let (Some(late), Some(library), Some(dir)) = (
            subtitle_runtime.late_upload.as_ref(),
            library.as_ref(),
            thumbnail_data_dir.as_ref(),
        ) {
            let (cloud, staging) = crate::wiring::library::subtitle_write_ports(
                drive_service.clone(),
                trash_service.clone(),
                transfer.clone(),
                upload_sources.clone(),
                dir,
            );
            late.attach(super::super::subtitle_ai::library_upload(
                session.clone(),
                drive_service.clone(),
                library.clone(),
                staging,
                cloud,
            ));
        }
        let subtitle_ai = Arc::new(subtitle_runtime);
        let work_progress: Arc<dyn mypikpak_core::collections::works::WorkProgressSource> =
            Arc::new(mypikpak_core::collections::works::HistoryProgressSource(
                play_history.clone(),
            ));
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
            link_preview_enabled.clone(),
            notifications.clone(),
            settings_assembly,
            wallpaper_source,
            settings_clock,
        );
        Ok(Self {
            library,
            library_sync_notifier,
            collections: collection_store.map(|store| {
                Arc::new(mypikpak_core::collections::CollectionService::new(
                    session.clone(),
                    store,
                    work_progress,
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
            scrape: None,
            site_browser: None,
            preview_job: Default::default(),
            subtitle_worker: Default::default(),
            subtitle_server: None,
            nfo_reader,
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
            link_preview_enabled,
            link_preview_source: Mutex::new(None),
            link_preview_cache: crate::wiring::preview::LinkPreviewCache::default(),
            clipboard_share_last_seq: Mutex::new(None),
            clipboard_magnet_last_seq: Mutex::new(None),
            clipboard_sequence_source: Mutex::new(None),
            clip_popup: Default::default(),
            pending_external_magnets: Mutex::new(VecDeque::new()),
            clipboard_fail_once: AtomicBool::new(false),
            session,
            account,
            capability,
            capability_reads: AtomicUsize::new(0),
            streams: WindowStreams::new(tasks.clone()),
            tasks,
            transfer,
            cloud,
            cloud_grants,
            destinations,
            picker: transfers.picker,
            settings,
            notifications,
            wallpaper_store,
            upload_sources,
            drop_inbox: Arc::new(crate::platform::upload_drop::DropInbox::system()),
            upload_drag_throttle: Mutex::new(None),
            upload_completion,
            upload_observer: observed_drive,
            upload_picker: uploads.map(|upload| upload.picker),
            close_guard: Mutex::new(mypikpak_core::desktop_policy::CloseGuard::default()),
            playback,
            subtitle_ai,
            play_history,
            media_handles: Arc::new(super::super::media_handles::MediaHandleRegistry::default()),
            data_dir: thumbnail_data_dir,
            thumbnails,
            thumbnail_handles: Arc::new(
                super::super::thumbnail_handles::ThumbnailHandleRegistry::default(),
            ),
            preview_images: None,
            feedback_hub,
            viewer_windows,
            pending_viewer_opens: Default::default(),
            mpv_controller,
            viewer_window_seq: Default::default(),
            workspace_open_seq: Default::default(),
            startup: Default::default(),
            clock: transfers.clock,
            clear_upload_folder_account: None,
            post_logout: None,
        })
    }
}
