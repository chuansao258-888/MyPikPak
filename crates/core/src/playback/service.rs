use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, FilmQueue, HistoryFilter, MediaCategory, PlaybackAction, PlaybackId,
        PlaybackPhase, PlaybackState, ProgressReason, SessionKey, WindowLabel,
    },
};

use super::{
    DefaultAppOpener, FilmSource, HistoryService, HostActionSink, MediaContent,
    MediaSessionController, OpenedPlayback, PlaybackRemote, ports::MediaDescriptor,
    session::WindowSlot,
};
use crate::{
    capability::CapabilityService,
    playback::{
        film,
        session::{DomainErrorKind, OpenGate, SessionCore, SessionOwner, SessionRecord},
    },
    session::SessionService,
};

pub const STREAM_RESOLVE_OPERATION: &str = "media.stream.resolve";

/// M8-R51: the media controller serves video and audio only; image sessions
/// never start, drive, or release a controller.
pub(super) fn uses_controller(category: MediaCategory) -> bool {
    matches!(category, MediaCategory::Video | MediaCategory::Audio)
}

/// Caller context carried through a step/select reopen (M8-R28).
struct ReopenContext<'a> {
    key: &'a SessionKey,
    expected_session_id: &'a str,
    account: &'a str,
    epoch: u64,
}

pub struct PlaybackService {
    pub(super) capability: Arc<CapabilityService>,
    pub(super) session: Arc<SessionService>,
    pub(super) remote: Arc<dyn PlaybackRemote>,
    pub(super) film_source: Arc<dyn FilmSource>,
    pub(super) controller: Arc<dyn MediaSessionController>,
    pub(super) history: Arc<HistoryService>,
    pub(super) opener: Arc<dyn DefaultAppOpener>,
    pub(super) host_sink: Arc<dyn HostActionSink>,
    pub(super) media_content: Option<Arc<dyn MediaContent>>,
    pub(super) windows: Mutex<HashMap<String, WindowSlot>>,
    pub(super) open_gates: Mutex<HashMap<String, OpenGate>>,
    pub(super) next_playback_id: AtomicU64,
    pub(super) stale_events: AtomicU64,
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
        Self {
            capability,
            session,
            remote,
            film_source,
            controller,
            history,
            opener,
            host_sink,
            media_content: None,
            windows: Mutex::new(HashMap::new()),
            open_gates: Mutex::new(HashMap::new()),
            next_playback_id: AtomicU64::new(1),
            stale_events: AtomicU64::new(0),
        }
    }

    pub fn with_media_content(mut self, media_content: Arc<dyn MediaContent>) -> Self {
        self.media_content = Some(media_content);
        self
    }

    pub(super) async fn start_controller(
        &self,
        category: MediaCategory,
        key: &SessionKey,
    ) -> Result<(), DomainError> {
        if uses_controller(category) {
            self.controller.start(key).await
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
        if expected_session_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                Ok((account.clone(), epoch))
            })
    }

    /// M8-R17 order: capability and input, account fence, entry read, resolve,
    /// film listing, second account fence, one-shot commit. Nothing before the
    /// commit may touch or release the session that already owns the window.
    /// Opens of one window are serialized (M8-R24).
    pub async fn open(
        &self,
        expected_session_id: &str,
        window: &str,
        entry_id: EntryId,
    ) -> Result<OpenedPlayback, DomainError> {
        self.capability.require_enabled(STREAM_RESOLVE_OPERATION)?;
        if window.trim().is_empty() || entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let _window_guard = self.enter_open_gate(window).await;
        let (account, epoch) = self.fence(expected_session_id)?;
        let metadata = match self.film_source.entry(&account, &entry_id).await {
            Ok(metadata) => metadata,
            Err(error) => {
                return Err(self.open_remote_failed(expected_session_id, &entry_id, error));
            }
        };
        let descriptor = match self.remote.resolve(&account, &entry_id).await {
            Ok(descriptor) => descriptor,
            Err(error) => {
                return Err(self.open_remote_failed(expected_session_id, &entry_id, error));
            }
        };
        let film = film::build_queue(&*self.film_source, &account, &metadata).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let resume_from_ms = Self::resume_from_history(
            &self.history,
            expected_session_id,
            &entry_id,
            metadata.category,
        );
        let owner = SessionOwner {
            account: account.clone(),
            login_session: expected_session_id.to_owned(),
            login_epoch: epoch,
        };
        let (key, record, replaced) =
            self.commit_window(window, &owner, film, &descriptor, resume_from_ms);
        let _command = record.command_lock.lock().await;
        if let Err(error) = self
            .history
            .begin_session(key.clone(), &account, &entry_id.0)
        {
            // A plain local failure may restore the displaced session (M8A-43).
            self.rollback_open(window, &record, replaced, true).await;
            return Err(error);
        }
        // M8-R23: a failing start leaves everything as it was; nothing was
        // started, so nothing may be released.
        if let Err(error) = self.start_controller(metadata.category, &key).await {
            self.history.end_session(&key);
            // M8A-43: only a plain start failure restores the displaced
            // session; after a close claim or login change it is released.
            let plain = self.still_owned(&record).is_ok();
            self.rollback_open(window, &record, replaced, plain).await;
            return Err(error);
        }
        // M8-R24: re-check after the start. A close that claimed the record in
        // the meantime cannot reach the controller, so this side releases it.
        if let Err(kind) = self.still_owned(&record) {
            self.release_if_used(metadata.category, &key).await;
            self.history.end_session(&key);
            self.rollback_open(window, &record, replaced, false).await;
            return Err(match kind {
                DomainErrorKind::Closed => DomainError::StaleSession,
                DomainErrorKind::Changed => DomainError::SessionChanged,
            });
        }
        record
            .controller_live
            .store(uses_controller(metadata.category), Ordering::Release);
        record.set_phase(PlaybackPhase::Playing);
        // M8-R27: a successful open writes the history row of any category.
        let _ = self.history.record_open(
            &key,
            &metadata,
            resume_from_ms.unwrap_or(0),
            descriptor.duration_ms,
        );
        drop(_command);
        if let Some(previous) = replaced {
            // The old session is released only after the new one is live; the
            // claim in claim_and_release keeps it exactly-once (M8-R17/M8A-14).
            self.claim_and_release(&previous.record).await;
        }
        Ok(OpenedPlayback {
            resume_from_ms,
            ..Self::snapshot(&record)
        })
    }

    fn open_remote_failed(
        &self,
        expected_session_id: &str,
        entry_id: &EntryId,
        error: DomainError,
    ) -> DomainError {
        if error == DomainError::DriveNotFound {
            // M8-R15: a missing entry marks its history row unavailable.
            let _ = self
                .history
                .mark_unavailable(expected_session_id, &entry_id.0);
        }
        error
    }

    /// One-shot commit under the map lock only (no await inside, M8-R17).
    fn commit_window(
        &self,
        window: &str,
        owner: &SessionOwner,
        film: FilmQueue,
        descriptor: &MediaDescriptor,
        resume_from_ms: Option<u64>,
    ) -> (SessionKey, Arc<SessionRecord>, Option<WindowSlot>) {
        let mut windows = self.windows.lock().unwrap();
        let generation = windows.get(window).map_or(0, |slot| slot.generation) + 1;
        let record = Arc::new(SessionRecord {
            playback_id: PlaybackId(format!(
                "p-{}",
                self.next_playback_id.fetch_add(1, Ordering::Relaxed)
            )),
            window_label: WindowLabel(window.to_owned()),
            account: owner.account.clone(),
            login_session: owner.login_session.clone(),
            login_epoch: owner.login_epoch,
            released: AtomicBool::new(false),
            controller_live: AtomicBool::new(false),
            command_lock: Default::default(),
            core: Mutex::new(SessionCore {
                generation,
                film,
                state: PlaybackState {
                    phase: PlaybackPhase::Loading,
                    position_ms: resume_from_ms.unwrap_or(0),
                    duration_ms: descriptor.duration_ms,
                    variant_id: descriptor
                        .variants
                        .first()
                        .map(|variant| variant.variant_id.clone()),
                },
                variants: descriptor.variants.clone(),
                resume_from_ms,
                subscriber: None,
            }),
        });
        let key = record.key();
        let replaced = windows.insert(
            window.to_owned(),
            WindowSlot {
                record: Arc::clone(&record),
                generation,
            },
        );
        (key, record, replaced)
    }

    pub async fn control(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        action: PlaybackAction,
    ) -> Result<OpenedPlayback, DomainError> {
        let (account, epoch) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        match action {
            PlaybackAction::Play | PlaybackAction::Pause | PlaybackAction::Toggle
                if !uses_controller(record.current_entry().category) =>
            {
                Err(DomainError::InvalidInput)
            }
            PlaybackAction::StepPrev | PlaybackAction::StepNext => {
                self.step(&record, key, expected_session_id, &account, epoch, action)
                    .await
            }
            PlaybackAction::Select(ref target) => {
                self.select(&record, key, expected_session_id, &account, epoch, target)
                    .await
            }
            PlaybackAction::Play => {
                self.controller.play(key).await?;
                record.set_phase(PlaybackPhase::Playing);
                Ok(Self::snapshot(&record))
            }
            PlaybackAction::Pause => {
                self.controller.pause(key).await?;
                record.set_phase(PlaybackPhase::Paused);
                self.flush_progress(&record, key, ProgressReason::Pause);
                Ok(Self::snapshot(&record))
            }
            // M8-R19: toggle must drive the controller, not just flip the phase.
            PlaybackAction::Toggle => {
                if record.current_phase() == PlaybackPhase::Playing {
                    self.controller.pause(key).await?;
                    record.set_phase(PlaybackPhase::Paused);
                    self.flush_progress(&record, key, ProgressReason::Pause);
                } else {
                    self.controller.play(key).await?;
                    record.set_phase(PlaybackPhase::Playing);
                }
                Ok(Self::snapshot(&record))
            }
        }
    }

    /// M8-R13: a step is a reopen in the same window, so the generation grows
    /// and the old key dies. Boundary steps do nothing (M8-R12: no wrapping).
    async fn step(
        &self,
        record: &Arc<SessionRecord>,
        key: &SessionKey,
        expected_session_id: &str,
        account: &str,
        epoch: u64,
        action: PlaybackAction,
    ) -> Result<OpenedPlayback, DomainError> {
        let delta = match action {
            PlaybackAction::StepPrev => -1,
            _ => 1,
        };
        let Some((stepped, next_entry)) = film::step_queue(&record.current_film(), delta) else {
            // Boundary: no wrapping, no side effects (the 201 state belongs to the UI).
            return Ok(Self::snapshot(record));
        };
        let ctx = ReopenContext {
            key,
            expected_session_id,
            account,
            epoch,
        };
        self.reopen(record, &ctx, stepped, next_entry).await
    }

    /// M8-R28: select jumps to a queue member; outside the queue it is
    /// InvalidInput with zero side effects, and the current item is a no-op.
    async fn select(
        &self,
        record: &Arc<SessionRecord>,
        key: &SessionKey,
        expected_session_id: &str,
        account: &str,
        epoch: u64,
        target: &EntryId,
    ) -> Result<OpenedPlayback, DomainError> {
        let film = record.current_film();
        let Some(index) = film.items.iter().position(|item| item.entry_id == *target) else {
            return Err(DomainError::InvalidInput);
        };
        if index as u32 == film.index {
            return Ok(Self::snapshot(record));
        }
        let mut stepped = film.clone();
        stepped.index = index as u32;
        let next_entry = stepped.items[index].clone();
        let ctx = ReopenContext {
            key,
            expected_session_id,
            account,
            epoch,
        };
        self.reopen(record, &ctx, stepped, next_entry).await
    }

    /// Shared step/select body (M8-R23/R24): start the new generation first,
    /// re-check ownership after the start, then commit. M8A-44: an error of the
    /// old generation's release cannot undo the successful new start, so the
    /// commit continues (release_once is idempotent by contract).
    async fn reopen(
        &self,
        record: &Arc<SessionRecord>,
        ctx: &ReopenContext<'_>,
        stepped: FilmQueue,
        next_entry: mypikpak_domain::playback::MediaEntryRef,
    ) -> Result<OpenedPlayback, DomainError> {
        let key = ctx.key;
        let account = ctx.account;
        let descriptor = self.remote.resolve(account, &next_entry.entry_id).await?;
        // M8A-16: an answer that arrives after an account switch must not commit.
        self.session
            .with_committed_account(ctx.expected_session_id, Some(ctx.epoch), |_, _| Ok(()))?;
        if !record.holds(key) || record.account != account {
            return Err(DomainError::StaleSession);
        }
        let new_key = record.key_with(key.generation + 1);
        self.start_controller(next_entry.category, &new_key).await?;
        if let Err(kind) = self.still_owned(record) {
            self.release_if_used(next_entry.category, &new_key).await;
            return Err(match kind {
                DomainErrorKind::Closed => DomainError::StaleSession,
                DomainErrorKind::Changed => DomainError::SessionChanged,
            });
        }
        let was_live = record
            .controller_live
            .swap(uses_controller(next_entry.category), Ordering::AcqRel);
        if was_live {
            let _ = self.controller.release_once(key).await;
        }
        self.flush_progress(record, key, ProgressReason::Switch);
        self.history.end_session(key);
        let _ = self
            .history
            .begin_session(new_key.clone(), account, &next_entry.entry_id.0);
        let resume_from_ms = Self::resume_from_history(
            &self.history,
            ctx.expected_session_id,
            &next_entry.entry_id,
            next_entry.category,
        );
        record.apply_step(&new_key, stepped, &descriptor, resume_from_ms);
        let _ = self.history.record_open(
            &new_key,
            &next_entry,
            resume_from_ms.unwrap_or(0),
            descriptor.duration_ms,
        );
        Ok(OpenedPlayback {
            resume_from_ms,
            ..Self::snapshot(record)
        })
    }

    pub async fn close(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<(), DomainError> {
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        record.released.store(true, Ordering::Release);
        {
            let mut windows = self.windows.lock().unwrap();
            if windows
                .get(&key.window_label.0)
                .is_some_and(|slot| Arc::ptr_eq(&slot.record, &record))
            {
                windows.remove(&key.window_label.0);
            }
        }
        self.release_controller_locked(&record).await;
        self.prune_open_gate(&key.window_label.0);
        Ok(())
    }

    pub(super) fn flush_progress(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        reason: ProgressReason,
    ) {
        let entry = record.current_entry();
        let (position_ms, duration_ms) = record.position_and_duration();
        let _ = self
            .history
            .record_progress(key, &entry, position_ms, duration_ms, reason);
    }

    /// M8-R22/M8-R15/M8-R27: images never resume; only a video or audio row of
    /// this entry with a real position yields one — position 0 (opened images,
    /// watched-to-the-end rows) still reports None.
    fn resume_from_history(
        history: &HistoryService,
        expected_session_id: &str,
        entry_id: &EntryId,
        category: MediaCategory,
    ) -> Option<u64> {
        if matches!(category, MediaCategory::Image) {
            return None;
        }
        history
            .list(expected_session_id, HistoryFilter::Resumable)
            .ok()?
            .into_iter()
            .find(|row| row.entry_id == *entry_id)
            .map(|row| row.position_ms)
            .filter(|position| *position > 0)
    }

    pub(super) fn snapshot(record: &SessionRecord) -> OpenedPlayback {
        let core = record.core.lock().unwrap();
        OpenedPlayback {
            key: record.key_with(core.generation),
            state: core.state.clone(),
            film: core.film.clone(),
            variants: core.variants.clone(),
            resume_from_ms: None,
        }
    }
}
