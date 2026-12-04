use std::sync::{Arc, atomic::Ordering};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, FilmQueue, MediaEntryRef, PlaybackAction, PlaybackPhase, ProgressReason,
        SessionKey,
    },
};

use super::{
    MediaStart, OpenedPlayback, PlaybackService,
    events::PendingKeyGuard,
    film,
    open::select_initial_variant,
    service::{is_blocked_phase, uses_controller},
    session::{DomainErrorKind, SessionRecord},
};

struct ReopenContext<'a> {
    key: &'a SessionKey,
    expected_session_id: &'a str,
    account: &'a str,
    epoch: u64,
}

impl PlaybackService {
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
                let phase = record.current_phase();
                if is_blocked_phase(phase) {
                    return Err(DomainError::InvalidInput);
                }
                if phase == PlaybackPhase::Ended {
                    self.controller.seek(key, 0).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                    self.controller.play(key).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                    record.set_position(0);
                } else {
                    self.controller.play(key).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                }
                record.set_phase(PlaybackPhase::Playing);
                Ok(Self::snapshot(&record))
            }
            PlaybackAction::Pause => {
                if is_blocked_phase(record.current_phase()) {
                    return Err(DomainError::InvalidInput);
                }
                self.controller.pause(key).await?;
                self.still_owned(&record)
                    .map_err(DomainErrorKind::into_error)?;
                record.set_phase(PlaybackPhase::Paused);
                self.flush_progress(&record, key, ProgressReason::Pause);
                Ok(Self::snapshot(&record))
            }
            PlaybackAction::Toggle => {
                let phase = record.current_phase();
                if is_blocked_phase(phase) {
                    return Err(DomainError::InvalidInput);
                }
                if phase == PlaybackPhase::Playing {
                    self.controller.pause(key).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                    record.set_phase(PlaybackPhase::Paused);
                    self.flush_progress(&record, key, ProgressReason::Pause);
                } else if phase == PlaybackPhase::Ended {
                    self.controller.seek(key, 0).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                    self.controller.play(key).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                    record.set_position(0);
                    record.set_phase(PlaybackPhase::Playing);
                } else {
                    self.controller.play(key).await?;
                    self.still_owned(&record)
                        .map_err(DomainErrorKind::into_error)?;
                    record.set_phase(PlaybackPhase::Playing);
                }
                Ok(Self::snapshot(&record))
            }
        }
    }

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

    async fn reopen(
        &self,
        record: &Arc<SessionRecord>,
        ctx: &ReopenContext<'_>,
        stepped: FilmQueue,
        next_entry: MediaEntryRef,
    ) -> Result<OpenedPlayback, DomainError> {
        let key = ctx.key;
        let account = ctx.account;
        let (descriptor, initial_grant) = match self
            .remote
            .resolve_open(account, &next_entry.entry_id)
            .await?
        {
            Some(resolved) => (resolved.descriptor, resolved.initial_grant),
            None => {
                let descriptor =
                    if next_entry.category == mypikpak_domain::playback::MediaCategory::Text {
                        super::ports::MediaDescriptor {
                            duration_ms: 0,
                            variants: Vec::new(),
                        }
                    } else {
                        self.remote.resolve(account, &next_entry.entry_id).await?
                    };
                (descriptor, None)
            }
        };
        // VWR-B13: Phase 0 resolves only over the network; Phase A adds the
        // cache branch and reports `source=cache` here.
        self.diag
            .switch_resolve_done(&key.window_label.0, "network");
        let selected_variant = select_initial_variant(next_entry.category, &descriptor.variants)?;
        self.session
            .with_committed_account(ctx.expected_session_id, Some(ctx.epoch), |_, _| Ok(()))?;
        if !record.holds(key) || record.account != account {
            return Err(DomainError::StaleSession);
        }
        let resume_from_ms = Self::resume_from_history(
            &self.history,
            ctx.expected_session_id,
            &next_entry.entry_id,
            next_entry.category,
        );
        let prev_state = record.current_state();
        let (media_start, cached_grant) = if let Some(ref variant_id) = selected_variant {
            let grant = match initial_grant {
                Some(grant) => grant,
                None => {
                    self.remote
                        .refresh(account, &next_entry.entry_id, variant_id)
                        .await?
                }
            };
            self.session.with_committed_account(
                ctx.expected_session_id,
                Some(ctx.epoch),
                |_, _| Ok(()),
            )?;
            if !record.holds(key) || record.account != account {
                return Err(DomainError::StaleSession);
            }
            (
                Some(MediaStart {
                    account: account.to_owned(),
                    grant,
                    variant_id: variant_id.clone(),
                    position_ms: resume_from_ms.unwrap_or(0),
                    rate: prev_state.rate,
                    volume: prev_state.volume,
                    muted: prev_state.muted,
                    paused: false,
                    audio_track: None,
                    subtitle: None,
                }),
                None,
            )
        } else {
            (None, initial_grant)
        };
        let new_key = record.key_with(key.generation + 1);
        let guard = PendingKeyGuard::new(record, new_key.clone());
        self.start_controller(next_entry.category, &new_key, media_start)
            .await?;
        self.diag.switch_started(&key.window_label.0);
        if let Err(kind) = self.still_owned(record) {
            self.release_if_used(next_entry.category, &new_key).await;
            return Err(kind.into_error());
        }
        let was_live = record
            .controller_live
            .swap(uses_controller(next_entry.category), Ordering::AcqRel);
        if was_live {
            let _ = self.controller.release_once(key).await;
            self.diag.switch_old_released(&key.window_label.0);
        }
        self.flush_progress(record, key, ProgressReason::Switch);
        self.history.end_session(key);
        let _ = self
            .history
            .begin_session(new_key.clone(), account, &next_entry.entry_id.0);
        let _ = self.history.record_open(
            &new_key,
            &next_entry,
            resume_from_ms.unwrap_or(0),
            descriptor.duration_ms,
        );
        guard.disarm();
        self.commit_and_drain_pending(record, &new_key, true, |core| {
            SessionRecord::apply_step_locked(
                core,
                &new_key,
                stepped,
                &descriptor,
                selected_variant,
                cached_grant,
                resume_from_ms,
            );
        })
        .await;
        self.diag.switch_committed(&key.window_label.0);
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
}
