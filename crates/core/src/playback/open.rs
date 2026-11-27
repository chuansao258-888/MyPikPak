use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, FilmQueue, HistoryFilter, MediaCategory, MediaVariant, PlaybackId, PlaybackPhase,
        PlaybackRate, PlaybackState, SessionKey, VariantLabel, WindowLabel,
    },
};

use super::{
    HistoryService, MediaStart, OpenedPlayback, PlaybackService, STREAM_RESOLVE_OPERATION, film,
    ports::MediaDescriptor,
    service::uses_controller,
    session::{SessionCore, SessionOwner, SessionRecord, WindowSlot},
};

/// M8-R56: pick the first selectable variant in Original -> 720p -> 480p order.
/// Video/audio with no selectable variant returns `media_unavailable` (`DriveNotFound`).
pub(super) fn select_initial_variant(
    category: MediaCategory,
    variants: &[MediaVariant],
) -> Result<Option<String>, DomainError> {
    if !uses_controller(category) {
        return Ok(None);
    }
    let priority = [
        VariantLabel::Original,
        VariantLabel::P720,
        VariantLabel::P480,
    ];
    for wanted in priority {
        if let Some(found) = variants.iter().find(|v| v.selectable && v.label == wanted) {
            return Ok(Some(found.variant_id.clone()));
        }
    }
    Err(DomainError::DriveNotFound)
}

impl PlaybackService {
    /// M8-R17/M8-R56 order: capability and input, account fence, entry read,
    /// resolve, variant selection + stream grant, film listing, second account
    /// fence, one-shot commit. Nothing before the commit may touch or release
    /// the session that already owns the window.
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
        let descriptor = if metadata.category == MediaCategory::Text {
            MediaDescriptor {
                duration_ms: 0,
                variants: Vec::new(),
            }
        } else {
            match self.remote.resolve(&account, &entry_id).await {
                Ok(descriptor) => descriptor,
                Err(error) => {
                    return Err(self.open_remote_failed(expected_session_id, &entry_id, error));
                }
            }
        };
        let selected_variant = select_initial_variant(metadata.category, &descriptor.variants)?;
        let film = film::build_queue(&*self.film_source, &account, &metadata).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let resume_from_ms = Self::resume_from_history(
            &self.history,
            expected_session_id,
            &entry_id,
            metadata.category,
        );
        let media_start = if let Some(ref variant_id) = selected_variant {
            let grant = self.remote.refresh(&account, &entry_id, variant_id).await?;
            Some(MediaStart {
                account: account.clone(),
                grant,
                variant_id: variant_id.clone(),
                position_ms: resume_from_ms.unwrap_or(0),
                rate: PlaybackRate::R1_0,
                volume: 100,
                muted: false,
                paused: false,
                audio_track: None,
                subtitle: None,
            })
        } else {
            None
        };
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let owner = SessionOwner {
            account: account.clone(),
            login_session: expected_session_id.to_owned(),
            login_epoch: epoch,
        };
        let (key, record, replaced) = self.commit_window(
            window,
            &owner,
            film,
            &descriptor,
            selected_variant,
            resume_from_ms,
        );
        let _command = record.command_lock.lock().await;
        if let Err(error) = self
            .history
            .begin_session(key.clone(), &account, &entry_id.0)
        {
            self.rollback_open(window, &record, replaced, true).await;
            return Err(error);
        }
        if let Err(error) = self
            .start_controller(metadata.category, &key, media_start)
            .await
        {
            self.history.end_session(&key);
            let plain = self.still_owned(&record).is_ok();
            self.rollback_open(window, &record, replaced, plain).await;
            return Err(error);
        }
        if let Err(kind) = self.still_owned(&record) {
            self.release_if_used(metadata.category, &key).await;
            self.history.end_session(&key);
            self.rollback_open(window, &record, replaced, false).await;
            return Err(kind.into_error());
        }
        record
            .controller_live
            .store(uses_controller(metadata.category), Ordering::Release);
        record.set_phase(PlaybackPhase::Playing);
        let _ = self.history.record_open(
            &key,
            &metadata,
            resume_from_ms.unwrap_or(0),
            descriptor.duration_ms,
        );
        drop(_command);
        if let Some(previous) = replaced {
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
            let _ = self
                .history
                .mark_unavailable(expected_session_id, &entry_id.0);
        }
        error
    }

    fn commit_window(
        &self,
        window: &str,
        owner: &SessionOwner,
        film: FilmQueue,
        descriptor: &MediaDescriptor,
        variant_id: Option<String>,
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
            picker_active: AtomicBool::new(false),
            command_lock: Default::default(),
            core: Mutex::new(SessionCore {
                generation,
                film,
                state: PlaybackState {
                    phase: PlaybackPhase::Loading,
                    position_ms: resume_from_ms.unwrap_or(0),
                    duration_ms: descriptor.duration_ms,
                    variant_id,
                    rate: PlaybackRate::R1_0,
                    volume: 100,
                    muted: false,
                    audio_track: None,
                    subtitle_track: None,
                    tracks: Vec::new(),
                },
                variants: descriptor.variants.clone(),
                resume_from_ms,
                last_tick_emit_ms: None,
                subtitle_grants: VecDeque::new(),
                server_subtitles: Vec::new(),
                subscriber: None,
                pending_key: None,
                pending_events: Vec::new(),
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

    pub(super) fn resume_from_history(
        history: &HistoryService,
        expected_session_id: &str,
        entry_id: &EntryId,
        category: MediaCategory,
    ) -> Option<u64> {
        if matches!(category, MediaCategory::Image | MediaCategory::Text) {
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
}
