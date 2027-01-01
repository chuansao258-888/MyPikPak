use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicU64},
};

use mypikpak_domain::{
    error::DomainError,
    playback::{MediaCategory, MediaEntryRef, PlaybackPhase, ProgressReason, SessionKey},
};

use super::{
    DefaultAppOpener, ExternalLauncher, FilmSource, FilmSourceSiblings, HistoryService,
    HostActionSink, MediaContent, MediaSessionController, MediaStart, NoopPlaybackObserver,
    OpenedPlayback, PlaybackDiag, PlaybackObserver, PlaybackRemote, RememberedSubtitleChoice,
    ServerSubtitleFetcher, SiblingSource, SubtitleChoiceStore, SubtitlePicker,
    diag_port::NoopPlaybackDiag,
    gate::OpenGate,
    session::{SessionRecord, WindowSlot},
};
use crate::{capability::CapabilityService, session::SessionService, thumbnails::ThumbnailService};

pub const STREAM_RESOLVE_OPERATION: &str = "media.stream.resolve";
/// Gates the user-requested stream refresh. Grants issued as part of open,
/// step and variant switch belong to `media.stream.resolve`.
pub const STREAM_REFRESH_OPERATION: &str = "media.stream.refresh";
pub const SUBTITLE_FETCH_OPERATION: &str = "media.subtitle.fetch";

/// M8-R51: the media controller serves video and audio only; image sessions
/// never start, drive, or release a controller.
pub(super) fn uses_controller(category: MediaCategory) -> bool {
    category.has_streams()
}

pub(super) fn require_non_empty(value: &str) -> Result<(), DomainError> {
    if value.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(super) fn is_blocked_phase(phase: PlaybackPhase) -> bool {
    matches!(
        phase,
        PlaybackPhase::Loading | PlaybackPhase::Reconnecting | PlaybackPhase::Failed(_)
    )
}

pub struct PlaybackService {
    pub(super) foreground_gate: Arc<crate::drive::ForegroundActivityGate>,
    pub(super) capability: Arc<CapabilityService>,
    pub(super) session: Arc<SessionService>,
    pub(super) remote: Arc<dyn PlaybackRemote>,
    pub(super) observer: Arc<dyn PlaybackObserver>,
    pub(super) film_source: Arc<dyn FilmSource>,
    pub(super) sibling_source: Arc<dyn SiblingSource>,
    pub(super) controller: Arc<dyn MediaSessionController>,
    pub(super) history: Arc<HistoryService>,
    pub(super) opener: Arc<dyn DefaultAppOpener>,
    pub(super) host_sink: Arc<dyn HostActionSink>,
    pub(super) media_content: Option<Arc<dyn MediaContent>>,
    pub(super) thumbnail_service: Option<Arc<ThumbnailService>>,
    pub(super) subtitle_picker: Option<Arc<dyn SubtitlePicker>>,
    pub(super) external_launcher: Option<Arc<dyn ExternalLauncher>>,
    pub(super) subtitle_fetcher: Option<Arc<dyn ServerSubtitleFetcher>>,
    pub(super) display_store: Option<Arc<dyn crate::drive::FolderDisplayStore>>,
    pub(super) local_film_source: Option<Arc<dyn super::ports::LocalFilmSource>>,
    pub(super) windows: Mutex<HashMap<String, WindowSlot>>,
    pub(super) open_gates: Mutex<HashMap<String, OpenGate>>,
    pub(super) descriptor_cache: Arc<Mutex<super::descriptor_cache::DescriptorCache>>,
    pub(super) image_cache: Mutex<super::image_cache::ImageByteCache>,
    pub(super) next_playback_id: AtomicU64,
    pub(super) next_subtitle_grant_id: AtomicU64,
    pub(super) stale_events: AtomicU64,
    /// VWR-B13 debug switch-timeline port; no-op by default (PERF-V1 Phase 0).
    pub(super) diag: Arc<dyn PlaybackDiag>,
    pub(super) volume_preference: Arc<super::volume_preference::VolumePreference>,
    pub(super) preference_store: Option<Arc<dyn crate::settings::PreferenceStore>>,
    pub(super) settings_clock: Option<Arc<dyn crate::settings::SettingsClock>>,
    pub(super) subtitle_choice_store: Option<Arc<dyn SubtitleChoiceStore>>,
    pub(super) ai_subtitles: Mutex<Option<Arc<dyn super::AiSubtitleSource>>>,
    pub(super) tasks: crate::shared::tasks::TaskRegistry,
}

impl PlaybackService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Arc<dyn PlaybackRemote>,
        film_source: Arc<dyn FilmSource>,
        controller: Arc<dyn MediaSessionController>,
        history: Arc<HistoryService>,
        opener: Arc<dyn DefaultAppOpener>,
        host_sink: Arc<dyn HostActionSink>,
    ) -> Self {
        let sibling_source: Arc<dyn SiblingSource> =
            Arc::new(FilmSourceSiblings(film_source.clone()));
        Self {
            foreground_gate: Arc::new(crate::drive::ForegroundActivityGate::default()),
            capability,
            session,
            remote,
            observer: Arc::new(NoopPlaybackObserver),
            film_source,
            sibling_source,
            controller,
            history,
            opener,
            host_sink,
            media_content: None,
            thumbnail_service: None,
            subtitle_picker: None,
            external_launcher: None,
            subtitle_fetcher: None,
            display_store: None,
            local_film_source: None,
            windows: Mutex::new(HashMap::new()),
            open_gates: Mutex::new(HashMap::new()),
            descriptor_cache: Default::default(),
            image_cache: Mutex::new(super::image_cache::ImageByteCache::default()),
            next_playback_id: AtomicU64::new(1),
            next_subtitle_grant_id: AtomicU64::new(1),
            stale_events: AtomicU64::new(0),
            diag: Arc::new(NoopPlaybackDiag),
            volume_preference: Arc::new(super::volume_preference::VolumePreference::new(
                None, None,
            )),
            preference_store: None,
            settings_clock: None,
            subtitle_choice_store: None,
            ai_subtitles: Mutex::new(None),
            tasks: crate::shared::tasks::TaskRegistry::default(),
        }
    }

    pub fn with_observer(mut self, observer: Arc<dyn PlaybackObserver>) -> Self {
        self.observer = observer;
        self
    }

    pub fn with_sibling_source(mut self, sibling_source: Arc<dyn SiblingSource>) -> Self {
        self.sibling_source = sibling_source;
        self
    }

    pub fn with_preference_store(
        mut self,
        store: Arc<dyn crate::settings::PreferenceStore>,
    ) -> Self {
        self.preference_store = Some(store);
        self.rebuild_volume_preference();
        self
    }

    /// Supplies the wall-clock port used to timestamp preference writes. Core
    /// never reads the wall clock directly; hosts inject their clock.
    pub fn with_settings_clock(mut self, clock: Arc<dyn crate::settings::SettingsClock>) -> Self {
        self.settings_clock = Some(clock);
        self.rebuild_volume_preference();
        self
    }

    fn rebuild_volume_preference(&mut self) {
        self.volume_preference = Arc::new(super::volume_preference::VolumePreference::new(
            self.preference_store.clone(),
            self.settings_clock.clone(),
        ));
    }

    /// VWR-B13: installs the host-side switch timeline (debug builds only
    /// report; release hosts attach a no-op implementation). `new` keeps its
    /// signature so every existing caller is untouched (PV1-P16).
    pub fn with_diag(mut self, diag: Arc<dyn PlaybackDiag>) -> Self {
        self.diag = diag;
        self
    }

    pub fn with_foreground_gate(mut self, gate: Arc<crate::drive::ForegroundActivityGate>) -> Self {
        self.foreground_gate = gate;
        self
    }

    pub async fn wait_for_siblings(&self, window: &str) {
        let Some(record) = self.slot(window) else {
            return;
        };
        while !record.is_siblings_loaded() && !record.is_released() {
            let notified = record.siblings_notify.notified();
            if record.is_siblings_loaded() || record.is_released() {
                break;
            }
            notified.await;
        }
    }

    pub fn with_media_content(mut self, media_content: Arc<dyn MediaContent>) -> Self {
        self.media_content = Some(media_content);
        self
    }

    pub fn with_thumbnail_service(mut self, thumbnail_service: Arc<ThumbnailService>) -> Self {
        self.thumbnail_service = Some(thumbnail_service);
        self
    }

    pub fn with_subtitle_picker(mut self, subtitle_picker: Arc<dyn SubtitlePicker>) -> Self {
        self.subtitle_picker = Some(subtitle_picker);
        self
    }

    pub fn with_subtitle_fetcher(mut self, fetcher: Arc<dyn ServerSubtitleFetcher>) -> Self {
        self.subtitle_fetcher = Some(fetcher);
        self
    }

    /// Reuses the player's resolve operation to read a stream's length without
    /// starting or touching a playback session.
    pub async fn resolve_duration_ms(
        &self,
        account: &str,
        entry_id: &str,
    ) -> Result<u64, DomainError> {
        let entry = mypikpak_domain::playback::EntryId(entry_id.to_owned());
        self.remote
            .resolve(account, &entry)
            .await
            .map(|descriptor| descriptor.duration_ms)
    }

    pub fn with_subtitle_choice_store(mut self, store: Arc<dyn SubtitleChoiceStore>) -> Self {
        self.subtitle_choice_store = Some(store);
        self
    }

    pub(super) async fn remember_subtitle_choice(
        &self,
        account: &str,
        entry_id: &mypikpak_domain::playback::EntryId,
        choice: RememberedSubtitleChoice,
    ) {
        if entry_id.is_shared() {
            return;
        }
        if let Some(store) = self.subtitle_choice_store.as_ref() {
            let store = Arc::clone(store);
            let account = account.to_owned();
            let entry_id = entry_id.clone();
            let kind = choice.kind.clone();
            let refused =
                match crate::tasks::spawn_blocking(move || store.set(&account, &entry_id, &choice))
                    .await
                {
                    Ok(Ok(())) => false,
                    Ok(Err(_)) | Err(_) => true,
                };
            if refused {
                // Fixed text with the kind only: never a name or an id.
                self.diag.subtitle_choice_refused(&kind);
            }
        }
    }

    pub fn with_external_launcher(mut self, external_launcher: Arc<dyn ExternalLauncher>) -> Self {
        self.external_launcher = Some(external_launcher);
        self
    }

    pub fn with_display_store(
        mut self,
        display_store: Arc<dyn crate::drive::FolderDisplayStore>,
    ) -> Self {
        self.display_store = Some(display_store);
        self
    }

    pub fn with_local_film_source(
        mut self,
        local_film_source: Arc<dyn super::ports::LocalFilmSource>,
    ) -> Self {
        self.local_film_source = Some(local_film_source);
        self
    }

    pub fn with_image_cache_limits(mut self, max_entries: usize, max_bytes: usize) -> Self {
        self.image_cache = Mutex::new(super::image_cache::ImageByteCache::new(
            max_entries,
            max_bytes,
        ));
        self
    }

    pub(super) async fn start_controller(
        &self,
        category: MediaCategory,
        key: &SessionKey,
        start: Option<MediaStart>,
    ) -> Result<(), DomainError> {
        if uses_controller(category) {
            let start = start.ok_or(DomainError::InvalidInput)?;
            self.controller.start(key, start).await
        } else {
            Ok(())
        }
    }

    pub(super) async fn release_if_used(&self, category: MediaCategory, key: &SessionKey) {
        if uses_controller(category) {
            let _ = self.controller.release_once(key).await;
        }
    }

    /// Committed account of the login session; empty ids are rejected at ingress.
    pub(super) fn fence(&self, expected_session_id: &str) -> Result<(String, u64), DomainError> {
        super::session::committed_account(&self.session, expected_session_id)
    }

    /// Resolves the live record, committed account and epoch for a media command.
    pub(super) fn command_target(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<(Arc<SessionRecord>, String, u64), DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        Ok((record, account, epoch))
    }

    /// Verifies ownership triple, account match, and that the session holds a
    /// video/audio entry (M8-R51: images reject video commands).
    pub(super) fn authorize_media_command(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<MediaEntryRef, DomainError> {
        if !record.holds(key) || !Self::owns(record, account) {
            return Err(DomainError::StaleSession);
        }
        let entry = record.current_entry();
        if !uses_controller(entry.category) {
            return Err(DomainError::InvalidInput);
        }
        Ok(entry)
    }

    pub(super) fn require_owner(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<(), DomainError> {
        if !record.holds(key) || !Self::owns(record, account) {
            return Err(DomainError::StaleSession);
        }
        Ok(())
    }

    pub(super) fn authorize_owned_command(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<(), DomainError> {
        self.authorize_media_command(record, key, account)?;
        self.still_owned(record)
            .map_err(super::session::DomainErrorKind::into_error)?;
        Ok(())
    }

    pub(super) async fn lock_command<'a>(
        &self,
        record: &'a SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<tokio::sync::MutexGuard<'a, ()>, DomainError> {
        let guard = record.command_lock.lock().await;
        self.authorize_media_command(record, key, account)?;
        Ok(guard)
    }

    pub(super) async fn lock_entry_command<'a>(
        &self,
        record: &'a SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<(tokio::sync::MutexGuard<'a, ()>, MediaEntryRef), DomainError> {
        let guard = record.command_lock.lock().await;
        let entry = self.authorize_media_command(record, key, account)?;
        Ok((guard, entry))
    }

    pub(super) async fn lock_owned_command<'a>(
        &self,
        record: &'a SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<tokio::sync::MutexGuard<'a, ()>, DomainError> {
        let guard = record.command_lock.lock().await;
        self.authorize_owned_command(record, key, account)?;
        Ok(guard)
    }

    pub(super) async fn lock_owner_command<'a>(
        &self,
        record: &'a SessionRecord,
        key: &SessionKey,
        account: &str,
    ) -> Result<tokio::sync::MutexGuard<'a, ()>, DomainError> {
        let guard = record.command_lock.lock().await;
        self.require_owner(record, key, account)?;
        Ok(guard)
    }

    pub(super) fn flush_progress(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        reason: ProgressReason,
    ) {
        let entry = record.current_entry();
        let (position_ms, duration_ms) = record.position_and_duration();
        if self.history.has_remote() {
            let history = Arc::clone(&self.history);
            let key = key.clone();
            self.tasks.spawn(
                "playback.flush-progress",
                crate::shared::tasks::TaskScope::Global,
                async move {
                    history
                        .report_server_progress(
                            &key,
                            entry.category,
                            position_ms,
                            duration_ms,
                            reason,
                        )
                        .await;
                },
            );
        }
    }

    pub(super) async fn flush_progress_now(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        reason: ProgressReason,
    ) {
        let entry = record.current_entry();
        let (position_ms, duration_ms) = record.position_and_duration();
        if self.history.has_remote() {
            self.history
                .report_server_progress(key, entry.category, position_ms, duration_ms, reason)
                .await;
        }
    }

    pub fn subtitle_grant_count(&self, window: &str) -> usize {
        self.slot(window)
            .map_or(0, |record| record.subtitle_grant_count())
    }

    pub(super) fn snapshot(record: &SessionRecord) -> OpenedPlayback {
        let core = crate::shared::sync::lock(&record.core);
        OpenedPlayback {
            key: record.key_with(core.generation),
            state: core.state.clone(),
            film: core.film.clone(),
            variants: core.variants.clone(),
            resume_from_ms: None,
        }
    }
}
