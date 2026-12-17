use std::sync::{Arc, Mutex};

use mypikpak_core::{
    capability::CapabilityService,
    playback::{
        DefaultAppOpener, ExternalLauncher, FilmSource, HistoryService, HostActionSink,
        MediaContent, MediaSessionController, PinFuture, PlaybackClock, PlaybackRemote,
        PlaybackService, ServerSubtitleFetcher, SubtitleChoiceStore, SubtitlePicker,
    },
    session::SessionService,
    settings::SettingsClock,
    tasks::WithTasks,
    thumbnails::ThumbnailService,
    trash::TokenSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{MediaEntryRef, SessionKey, ViewerHostAction},
};
use tokio::sync::mpsc;

use super::playback_disabled::{DisabledPlaybackPort, LocalDefaultAppOpener, WallPlaybackClock};

use crate::{
    ipc::dto::{WorkspaceFeedbackDto, WorkspaceFeedbackKindDto},
    windows::viewer::{DisabledViewerWindows, ViewerWindows},
};

pub struct PlaybackAssembly {
    pub remote: Option<Arc<dyn PlaybackRemote>>,
    pub history_remote: Option<Arc<dyn mypikpak_core::playback::PlayHistoryRemote>>,
    pub film_source: Option<Arc<dyn FilmSource>>,
    pub controller: Option<Arc<dyn MediaSessionController>>,
    pub media_content: Option<Arc<dyn MediaContent>>,
    pub subtitle_choice_store: Option<Arc<dyn SubtitleChoiceStore>>,
    pub opener: Option<Arc<dyn DefaultAppOpener>>,
    pub host_sink: Option<Arc<dyn HostActionSink>>,
    pub viewer_windows: Option<Arc<dyn ViewerWindows>>,
    pub subtitle_picker: Option<Arc<dyn SubtitlePicker>>,
    pub subtitle_fetcher: Option<Arc<dyn ServerSubtitleFetcher>>,
    pub external_launcher: Option<Arc<dyn ExternalLauncher>>,
    pub grant_resolver: Option<Arc<dyn crate::platform::mpv::GrantResolver>>,
    pub allow_file_in_debug: bool,
    /// M8-R98b F2: an already-built controller event stream (the dev-fake
    /// assembly routes `FakePlayback`'s synthetic first-restart events here);
    /// when set it is pumped like the mpv stream.
    pub controller_events:
        Option<mpsc::UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>>,
    pub proxy_option:
        Option<Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>>,
}

impl PlaybackAssembly {
    pub fn disabled(viewer_windows: Option<Arc<dyn ViewerWindows>>) -> Self {
        Self {
            remote: None,
            history_remote: None,
            film_source: None,
            controller: None,
            media_content: None,
            subtitle_choice_store: None,
            opener: None,
            host_sink: None,
            viewer_windows,
            subtitle_picker: None,
            subtitle_fetcher: None,
            external_launcher: None,
            grant_resolver: None,
            allow_file_in_debug: false,
            controller_events: None,
            proxy_option: None,
        }
    }
}

struct FeedbackSubscriber {
    window_label: String,
    expected_session_id: String,
    account: String,
    generation: u64,
    sender: mpsc::UnboundedSender<WorkspaceFeedbackDto>,
}

#[derive(Default)]
pub struct WorkspaceFeedbackHub {
    subscriber: Mutex<Option<FeedbackSubscriber>>,
}

impl WorkspaceFeedbackHub {
    pub fn subscribe(
        &self,
        window_label: &str,
        expected_session_id: &str,
        account: &str,
        generation: u64,
    ) -> mpsc::UnboundedReceiver<WorkspaceFeedbackDto> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut slot = self.subscriber.lock().unwrap();
        *slot = Some(FeedbackSubscriber {
            window_label: window_label.to_owned(),
            expected_session_id: expected_session_id.to_owned(),
            account: account.to_owned(),
            generation,
            sender,
        });
        receiver
    }

    pub fn emit_host_action(
        &self,
        session_service: &SessionService,
        action: &ViewerHostAction,
        entry: &MediaEntryRef,
        session: &SessionKey,
    ) -> bool {
        let slot = self.subscriber.lock().unwrap();
        let Some(sub) = slot.as_ref() else {
            return false;
        };
        let committed_matches = session_service
            .committed_account(&sub.expected_session_id)
            .map(|acc| acc == sub.account)
            .unwrap_or(false);
        if !committed_matches {
            return false;
        }
        sub.sender
            .send(WorkspaceFeedbackDto {
                playback_id: Some(session.playback_id.0.clone()),
                viewer_window_id: Some(session.window_label.0.clone()),
                workspace_window_id: sub.window_label.clone(),
                generation: Some(session.generation),
                expected_session_id: sub.expected_session_id.clone(),
                kind: WorkspaceFeedbackKindDto::HostActionRequested,
                action: Some(action.clone()),
                entry_id: Some(entry.entry_id.0.clone()),
                entry_name: Some(entry.entry_name.clone()),
                outcome_code: Some("accepted".to_owned()),
                message_key: Some(host_action_message_key(action).to_owned()),
                affected_count: None,
            })
            .is_ok()
    }

    /// M8-R98b-2: announce that this player window's open reached a terminal
    /// presentation state. `outcome` is `"revealed"`, `"failed"` or
    /// `"timeout"`; the workspace clears the clicked row's spinner on it.
    pub fn emit_open_outcome(
        &self,
        session_service: &SessionService,
        viewer_window_id: &str,
        entry_id: Option<&str>,
        outcome: &str,
    ) {
        let slot = self.subscriber.lock().unwrap();
        let Some(sub) = slot.as_ref() else {
            return;
        };
        if session_service
            .committed_account(&sub.expected_session_id)
            .is_err()
        {
            return;
        }
        let _ = sub.sender.send(WorkspaceFeedbackDto {
            playback_id: None,
            viewer_window_id: Some(viewer_window_id.to_owned()),
            workspace_window_id: sub.window_label.clone(),
            generation: None,
            expected_session_id: sub.expected_session_id.clone(),
            kind: WorkspaceFeedbackKindDto::PlayerWindowOpened,
            action: None,
            entry_id: entry_id.map(str::to_owned),
            entry_name: None,
            outcome_code: Some(outcome.to_owned()),
            message_key: None,
            affected_count: None,
        });
    }

    pub fn emit_default_app(&self, expected_session_id: &str, account: &str) {
        let slot = self.subscriber.lock().unwrap();
        let Some(sub) = slot.as_ref() else {
            return;
        };
        if sub.expected_session_id != expected_session_id || sub.account != account {
            return;
        }
        let _ = sub.sender.send(WorkspaceFeedbackDto {
            playback_id: None,
            viewer_window_id: None,
            workspace_window_id: sub.window_label.clone(),
            generation: None,
            expected_session_id: sub.expected_session_id.clone(),
            kind: WorkspaceFeedbackKindDto::DefaultAppOpened,
            action: None,
            entry_id: None,
            entry_name: None,
            outcome_code: Some("opened".to_owned()),
            message_key: Some("playback.default_app_opened".to_owned()),
            affected_count: None,
        });
    }

    pub fn retain_login_session(&self, active_login_session: Option<&str>) {
        let mut slot = self.subscriber.lock().unwrap();
        if slot
            .as_ref()
            .is_some_and(|sub| Some(sub.expected_session_id.as_str()) != active_login_session)
        {
            *slot = None;
        }
    }

    pub fn clear_window(&self, window_label: &str) {
        let mut slot = self.subscriber.lock().unwrap();
        if slot
            .as_ref()
            .is_some_and(|sub| sub.window_label == window_label)
        {
            *slot = None;
        }
    }

    pub fn clear_generation(&self, window_label: &str, generation: u64) {
        let mut slot = self.subscriber.lock().unwrap();
        if slot
            .as_ref()
            .is_some_and(|sub| sub.window_label == window_label && sub.generation == generation)
        {
            *slot = None;
        }
    }

    pub fn clear_all(&self) {
        *self.subscriber.lock().unwrap() = None;
    }
}

fn host_action_message_key(action: &ViewerHostAction) -> &'static str {
    match action {
        ViewerHostAction::Share => "playback.host_action.share",
        ViewerHostAction::Star => "playback.host_action.star",
        ViewerHostAction::ShowDetails => "playback.host_action.details",
        ViewerHostAction::DownloadToDevice => "playback.host_action.download",
        ViewerHostAction::Move => "playback.host_action.move",
        ViewerHostAction::Copy => "playback.host_action.copy",
        ViewerHostAction::Rename => "playback.host_action.rename",
        ViewerHostAction::MoveToTrash => "playback.host_action.trash",
        ViewerHostAction::OpenDefaultApp => "playback.host_action.open_default_app",
        ViewerHostAction::KeepLongEdge(_) => "playback.host_action.keep_long_edge",
    }
}

struct DesktopHostActionSink {
    session: Arc<SessionService>,
    hub: Arc<WorkspaceFeedbackHub>,
}

impl HostActionSink for DesktopHostActionSink {
    fn request<'a>(
        &'a self,
        action: &'a ViewerHostAction,
        entry: &'a MediaEntryRef,
        session: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        let accepted = self
            .hub
            .emit_host_action(&self.session, action, entry, session);
        Box::pin(async move { Ok(accepted) })
    }
}

pub async fn run_event_pump(
    svc: Arc<PlaybackService>,
    mut rx: mpsc::UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>,
) {
    while let Some(event) = rx.recv().await {
        if let Some(key) = svc.dispatch_media_event(event) {
            let Some(account) = svc.window_account(&key.window_label.0) else {
                continue;
            };
            let scope = crate::platform::tasks::registry().account_scope(&account);
            let svc = svc.clone();
            crate::platform::tasks::registry().spawn("playback.reconnect", scope, async move {
                svc.run_reconnect(key).await;
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_playback_services(
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    token_source: TokenSource,
    viewer_windows: Arc<dyn ViewerWindows>,
    mut assembly: PlaybackAssembly,
    display_store: Option<Arc<dyn mypikpak_core::drive::FolderDisplayStore>>,
    local_index: Option<Arc<dyn mypikpak_core::search::ports::SearchIndexStore>>,
    thumbnails: Arc<ThumbnailService>,
    foreground_gate: Arc<mypikpak_core::drive::ForegroundActivityGate>,
    preference_store: Arc<dyn mypikpak_core::settings::PreferenceStore>,
    settings_clock: Arc<dyn SettingsClock>,
) -> (
    Arc<PlaybackService>,
    Arc<HistoryService>,
    Arc<WorkspaceFeedbackHub>,
    Option<Arc<crate::platform::mpv::MpvController>>,
) {
    let feedback_hub = Arc::new(WorkspaceFeedbackHub::default());
    let clock: Arc<dyn PlaybackClock> = Arc::new(WallPlaybackClock);
    let history = Arc::new(
        HistoryService::new(clock, token_source, session.clone())
            .with_tasks(crate::platform::tasks::registry().clone())
            .with_remote_opt(assembly.history_remote.take())
            .with_subtitle_choice_store(assembly.subtitle_choice_store.clone()),
    );
    let disabled = Arc::new(DisabledPlaybackPort);
    let host_sink: Arc<dyn HostActionSink> = assembly.host_sink.unwrap_or_else(|| {
        Arc::new(DesktopHostActionSink {
            session: session.clone(),
            hub: feedback_hub.clone(),
        })
    });
    let remote = super::resolve_timeline::wrap(assembly.remote.unwrap_or_else(|| disabled.clone()));

    let mut mpv_rx = assembly.controller_events.take();
    let mut mpv_controller = None;
    let controller: Arc<dyn MediaSessionController> = match assembly.controller {
        Some(ctrl) => ctrl,
        None => match assembly.grant_resolver {
            Some(resolver) => match crate::platform::mpv::MpvLib::load_from_current_exe() {
                Ok(lib) => {
                    let (tx, rx) = mpsc::unbounded_channel();
                    let vw_reveal = viewer_windows.clone();
                    let vw = viewer_windows;
                    let wid_lookup: crate::platform::mpv::controller::WidLookup =
                        Arc::new(move |label| vw.hwnd(label));
                    let proxy_option = assembly.proxy_option.clone().unwrap_or_else(|| {
                        Arc::new(std::sync::RwLock::new(
                            crate::platform::mpv::proxy_option::MpvProxyOption::default(),
                        ))
                    });
                    let ctrl = Arc::new(crate::platform::mpv::MpvController::new_with_proxy(
                        lib,
                        resolver,
                        wid_lookup,
                        assembly.allow_file_in_debug,
                        tx,
                        proxy_option,
                    ));
                    // M8-R98-A: this open's first frame (or an open error)
                    // reveals the still-hidden player window. The hook is
                    // installed before any loadfile, and the window layer
                    // keeps the one-shot semantics per open.
                    ctrl.set_reveal_hook(Arc::new(move |label: &str, got_first_frame| {
                        if got_first_frame {
                            vw_reveal.reveal_on_first_frame(label);
                        } else {
                            vw_reveal.reveal_on_open_error(label);
                        }
                    }));
                    mpv_rx = Some(rx);
                    mpv_controller = Some(ctrl.clone());
                    ctrl
                }
                Err(_) => disabled.clone(),
            },
            None => disabled.clone(),
        },
    };

    let mut service = PlaybackService::new(
        capability,
        session,
        remote,
        assembly.film_source.unwrap_or_else(|| disabled.clone()),
        controller,
        history.clone(),
        assembly
            .opener
            .unwrap_or_else(|| Arc::new(LocalDefaultAppOpener)),
        host_sink,
    );
    service = service.with_foreground_gate(foreground_gate);
    service = service.with_preference_store(preference_store);
    service = service.with_settings_clock(settings_clock);
    // VWR-B13: switch-timeline port; a no-op implementation in release builds.
    service = service.with_diag(Arc::new(crate::platform::diag::PlaybackSwitchDiag));
    if let Some(media_content) = assembly.media_content {
        service = service.with_media_content(media_content);
    }
    service = service.with_thumbnail_service(thumbnails);
    if let Some(subtitle_picker) = assembly.subtitle_picker {
        service = service.with_subtitle_picker(subtitle_picker);
    }
    if let Some(subtitle_fetcher) = assembly.subtitle_fetcher {
        service = service.with_subtitle_fetcher(subtitle_fetcher);
    }
    if let Some(subtitle_choice_store) = assembly.subtitle_choice_store {
        service = service.with_subtitle_choice_store(subtitle_choice_store);
    }
    if let Some(external_launcher) = assembly.external_launcher {
        service = service.with_external_launcher(external_launcher);
    }
    if let Some(display_store) = display_store {
        service = service.with_display_store(display_store);
    }
    if let Some(local_index) = local_index {
        service = service.with_local_film_source(Arc::new(SearchIndexLocalFilmSource(local_index)));
    }
    let service = Arc::new(service);
    if let Some(rx) = mpv_rx
        && let Ok(handle) = tokio::runtime::Handle::try_current()
    {
        crate::platform::tasks::registry().spawn_on(
            &handle,
            "playback.event_pump",
            crate::platform::tasks::TaskScope::Global,
            run_event_pump(service.clone(), rx),
        );
    }
    (service, history, feedback_hub, mpv_controller)
}

pub fn default_viewer_windows(
    viewer_windows: Option<Arc<dyn ViewerWindows>>,
) -> Arc<dyn ViewerWindows> {
    viewer_windows.unwrap_or_else(|| Arc::new(DisabledViewerWindows))
}

struct SearchIndexLocalFilmSource(Arc<dyn mypikpak_core::search::ports::SearchIndexStore>);

impl mypikpak_core::playback::ports::LocalFilmSource for SearchIndexLocalFilmSource {
    fn folder_film(
        &self,
        account: &str,
        parent_id: Option<&mypikpak_domain::drive::EntryId>,
        category: mypikpak_domain::playback::MediaCategory,
    ) -> Option<mypikpak_core::playback::ports::LocalFolderFilm> {
        use mypikpak_domain::drive::{EntryCategory, EntryId, EntryKind};
        use mypikpak_domain::playback::MediaCategory;
        let parent = parent_id.map(|id| id.0.as_str());
        let coverage = self.0.folder_coverage(account, parent).ok()?;
        let rows = self.0.children(account, parent).ok()?;
        if !coverage.complete && rows.is_empty() {
            return None;
        }
        let items = rows
            .into_iter()
            .filter(|row| row.entry_kind == EntryKind::File)
            .filter(|row| match category {
                MediaCategory::Video => row.category == EntryCategory::Video,
                MediaCategory::Image => row.category == EntryCategory::Image,
                MediaCategory::Audio => row.category == EntryCategory::Audio,
                MediaCategory::Text => {
                    matches!(row.category, EntryCategory::Doc | EntryCategory::Other)
                        && row.display_name.rsplit_once('.').is_some_and(|(_, ext)| {
                            [
                                "txt", "md", "log", "json", "csv", "xml", "yaml", "yml", "ini",
                                "srt", "ass", "vtt", "nfo", "js", "ts", "py", "rs", "go", "java",
                                "c", "cpp", "h", "sh", "ps1", "bat", "html", "css",
                            ]
                            .contains(&ext.to_ascii_lowercase().as_str())
                        })
                }
            })
            .map(|row| MediaEntryRef {
                width: row.width,
                height: row.height,
                entry_id: EntryId(row.entry_id),
                entry_name: row.display_name,
                category,
                parent_id: row.parent_id.map(EntryId),
                size_bytes: row.size_bytes,
                modified_at: row
                    .modified_at_ms
                    .map(mypikpak_domain::time::format_rfc3339_utc_ms),
            })
            .collect();
        Some(mypikpak_core::playback::ports::LocalFolderFilm {
            complete: coverage.complete,
            items,
        })
    }
}

impl super::state::AppState {
    /// Single cleanup entry point for logout and login-session changes (M8-R40).
    pub async fn sync_playback_login_session(&self, active_login_session: Option<&str>) {
        let closed_labels = self
            .playback
            .retain_login_session(active_login_session)
            .await;
        for label in &closed_labels {
            self.viewer_windows.close(label);
            self.streams.remove_window(label);
        }
        self.media_handles.remove_windows(&closed_labels);
        if active_login_session.is_none() {
            self.media_handles.clear_all();
            self.viewer_windows.destroy_all();
        }
        self.feedback_hub.retain_login_session(active_login_session);
    }

    pub fn with_playback_services(
        instance: String,
        remote: Option<Arc<dyn mypikpak_core::session::AuthRemote>>,
        store: Arc<dyn mypikpak_core::session::CredentialStore>,
        drive: Option<Arc<dyn mypikpak_core::drive::DriveRemote>>,
        playback: PlaybackAssembly,
    ) -> Result<Self, mypikpak_core::capability::CatalogError> {
        Self::with_all_services(
            instance,
            remote,
            store,
            true,
            drive,
            super::assemblies::TransferAssembly::disabled(),
            super::assembly::ServiceAssemblies {
                adapter_kind: mypikpak_core::capability::AdapterKind::Fake,
                trash: None,
                token_source: None,
                share: None,
                uploads: None,
                cloud: None,
                archive: None,
                search: super::assemblies::SearchAssembly::disabled(),
                page_snapshots: None,
                settings: super::settings::SettingsAssembly {
                    store: Arc::new(super::settings::InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    magnet_protocol: None,
                    notifications: None,
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback,
                display_store: None,
                pin_store: None,
                collection_store: None,
                library_store: None,
                thumbnail_remote: None,
                thumbnail_link_store: None,
                thumbnail_data_dir: None,
            },
        )
    }

    /// Test/assembly constructor: playback ports plus a real search store, so
    /// `playback_open` can probe the local index before the network resolve
    /// (VWR-B17a).
    pub fn with_playback_and_search_services(
        instance: String,
        remote: Option<Arc<dyn mypikpak_core::session::AuthRemote>>,
        store: Arc<dyn mypikpak_core::session::CredentialStore>,
        drive: Option<Arc<dyn mypikpak_core::drive::DriveRemote>>,
        search: super::assemblies::SearchAssembly,
        playback: PlaybackAssembly,
    ) -> Result<Self, mypikpak_core::capability::CatalogError> {
        Self::with_all_services(
            instance,
            remote,
            store,
            true,
            drive,
            super::assemblies::TransferAssembly::disabled(),
            super::assembly::ServiceAssemblies {
                adapter_kind: mypikpak_core::capability::AdapterKind::Fake,
                trash: None,
                token_source: None,
                share: None,
                uploads: None,
                cloud: None,
                archive: None,
                search,
                page_snapshots: None,
                settings: super::settings::SettingsAssembly {
                    store: Arc::new(super::settings::InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    magnet_protocol: None,
                    notifications: None,
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback,
                display_store: None,
                pin_store: None,
                collection_store: None,
                library_store: None,
                thumbnail_remote: None,
                thumbnail_link_store: None,
                thumbnail_data_dir: None,
            },
        )
    }

    pub fn with_playback_and_host_services(
        instance: String,
        remote: Option<Arc<dyn mypikpak_core::session::AuthRemote>>,
        store: Arc<dyn mypikpak_core::session::CredentialStore>,
        drive: Option<Arc<dyn mypikpak_core::drive::DriveRemote>>,
        share: Option<Arc<dyn mypikpak_core::share::ShareRemote>>,
        trash: Option<Arc<dyn mypikpak_core::trash::TrashRemote>>,
        playback: PlaybackAssembly,
    ) -> Result<Self, mypikpak_core::capability::CatalogError> {
        Self::with_all_services(
            instance,
            remote,
            store,
            true,
            drive,
            super::assemblies::TransferAssembly::disabled(),
            super::assembly::ServiceAssemblies {
                adapter_kind: mypikpak_core::capability::AdapterKind::Fake,
                trash,
                token_source: None,
                share,
                uploads: None,
                cloud: None,
                archive: None,
                search: super::assemblies::SearchAssembly::disabled(),
                page_snapshots: None,
                settings: super::settings::SettingsAssembly {
                    store: Arc::new(super::settings::InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    magnet_protocol: None,
                    notifications: None,
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback,
                display_store: None,
                pin_store: None,
                collection_store: None,
                library_store: None,
                thumbnail_remote: None,
                thumbnail_link_store: None,
                thumbnail_data_dir: None,
            },
        )
    }
}
