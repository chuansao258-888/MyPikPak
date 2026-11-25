use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use mypikpak_core::{
    capability::CapabilityService,
    playback::{
        DefaultAppOpener, FilmSource, HistoryService, HostActionSink, MediaContent,
        MediaDescriptor, MediaSessionController, PinFuture, PlayHistoryStore,
        PlayHistoryStoreError, PlaybackClock, PlaybackRemote, PlaybackService, SiblingsPage,
    },
    session::SessionService,
    trash::TokenSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, HistoryClearScope, HistoryEntry, HistoryFilter, HistoryWriteVerdict,
        MediaCategory, MediaEntryRef, SessionKey, StreamGrant, ViewerHostAction,
    },
};
use tokio::sync::mpsc;

use crate::{
    ipc::dto::{WorkspaceFeedbackDto, WorkspaceFeedbackKindDto},
    windows::viewer::{DisabledViewerWindows, ViewerWindows},
};

pub struct PlaybackAssembly {
    pub remote: Option<Arc<dyn PlaybackRemote>>,
    pub film_source: Option<Arc<dyn FilmSource>>,
    pub controller: Option<Arc<dyn MediaSessionController>>,
    pub media_content: Option<Arc<dyn MediaContent>>,
    pub history_store: Option<Arc<dyn PlayHistoryStore>>,
    pub opener: Option<Arc<dyn DefaultAppOpener>>,
    pub host_sink: Option<Arc<dyn HostActionSink>>,
    pub viewer_windows: Option<Arc<dyn ViewerWindows>>,
}

impl PlaybackAssembly {
    pub fn disabled(
        history_store: Option<Arc<dyn PlayHistoryStore>>,
        viewer_windows: Option<Arc<dyn ViewerWindows>>,
    ) -> Self {
        Self {
            remote: None,
            film_source: None,
            controller: None,
            media_content: None,
            history_store,
            opener: None,
            host_sink: None,
            viewer_windows,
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

#[derive(Default)]
struct WallPlaybackClock;

impl PlaybackClock for WallPlaybackClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0)
    }
}

#[derive(Default)]
struct DisabledPlaybackPort;

impl PlaybackRemote for DisabledPlaybackPort {
    fn resolve<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn refresh<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

impl FilmSource for DisabledPlaybackPort {
    fn entry<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<mypikpak_domain::playback::MediaEntryRef, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    fn siblings<'a>(
        &'a self,
        _account: &'a str,
        _parent: Option<&'a EntryId>,
        _category: MediaCategory,
        _cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

impl MediaSessionController for DisabledPlaybackPort {
    fn start<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn play<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn pause<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn release_once<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
struct LocalDefaultAppOpener;

impl DefaultAppOpener for LocalDefaultAppOpener {
    fn open<'a>(&'a self, _entry: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::NoDefaultApp) })
    }
}

#[derive(Default)]
struct UnavailablePlayHistoryStore;

impl PlayHistoryStore for UnavailablePlayHistoryStore {
    fn epoch(&self, _account: &str) -> Result<u64, PlayHistoryStoreError> {
        Err(PlayHistoryStoreError::Failed)
    }

    fn upsert(
        &self,
        _account: &str,
        _entry: &HistoryEntry,
        _session_epoch: u64,
    ) -> Result<HistoryWriteVerdict, PlayHistoryStoreError> {
        Err(PlayHistoryStoreError::Failed)
    }

    fn list(
        &self,
        _account: &str,
        _filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, PlayHistoryStoreError> {
        Err(PlayHistoryStoreError::Failed)
    }

    fn mark_unavailable(
        &self,
        _account: &str,
        _entry_id: &str,
    ) -> Result<(), PlayHistoryStoreError> {
        Err(PlayHistoryStoreError::Failed)
    }

    fn mark_available(&self, _account: &str, _entry_id: &str) -> Result<(), PlayHistoryStoreError> {
        Err(PlayHistoryStoreError::Failed)
    }

    fn clear(
        &self,
        _account: &str,
        _scope: &HistoryClearScope,
    ) -> Result<(u64, u64), PlayHistoryStoreError> {
        Err(PlayHistoryStoreError::Failed)
    }
}

pub fn build_playback_services(
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    token_source: TokenSource,
    assembly: PlaybackAssembly,
) -> (
    Arc<PlaybackService>,
    Arc<HistoryService>,
    Arc<WorkspaceFeedbackHub>,
) {
    let feedback_hub = Arc::new(WorkspaceFeedbackHub::default());
    let clock: Arc<dyn PlaybackClock> = Arc::new(WallPlaybackClock);
    let history_store = assembly
        .history_store
        .unwrap_or_else(|| Arc::new(UnavailablePlayHistoryStore));
    let history = Arc::new(HistoryService::new(
        history_store,
        clock,
        token_source,
        session.clone(),
    ));
    let disabled = Arc::new(DisabledPlaybackPort);
    let host_sink: Arc<dyn HostActionSink> = assembly.host_sink.unwrap_or_else(|| {
        Arc::new(DesktopHostActionSink {
            session: session.clone(),
            hub: feedback_hub.clone(),
        })
    });
    let mut service = PlaybackService::new(
        capability,
        session,
        assembly.remote.unwrap_or_else(|| disabled.clone()),
        assembly.film_source.unwrap_or_else(|| disabled.clone()),
        assembly.controller.unwrap_or(disabled),
        history.clone(),
        assembly
            .opener
            .unwrap_or_else(|| Arc::new(LocalDefaultAppOpener)),
        host_sink,
    );
    if let Some(media_content) = assembly.media_content {
        service = service.with_media_content(media_content);
    }
    (Arc::new(service), history, feedback_hub)
}

pub fn default_viewer_windows(
    viewer_windows: Option<Arc<dyn ViewerWindows>>,
) -> Arc<dyn ViewerWindows> {
    viewer_windows.unwrap_or_else(|| Arc::new(DisabledViewerWindows))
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
                settings: super::settings::SettingsAssembly {
                    store: Arc::new(super::settings::InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    notifications: None,
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback,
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
                settings: super::settings::SettingsAssembly {
                    store: Arc::new(super::settings::InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    notifications: None,
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback,
            },
        )
    }
}
