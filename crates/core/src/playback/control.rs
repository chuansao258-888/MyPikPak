use std::{
    pin::Pin,
    sync::{Arc, atomic::Ordering},
};

use tokio::time::Sleep;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, FilmQueue, MediaEntryRef, PlaybackAction, PlaybackPhase, ProgressReason,
        SessionKey,
    },
};

use super::{
    OpenedPlayback, PLAYBACK_OPEN_TIMEOUT, PlaybackService,
    events::PendingKeyGuard,
    film,
    neighbor_prefetch::SwitchPrefetch,
    reopen_resolve::{ReopenContext, before_deadline, provisional_start_error},
    service::{is_blocked_phase, uses_controller},
    session::{DomainErrorKind, SessionRecord},
};

impl PlaybackService {
    pub async fn control(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        action: PlaybackAction,
    ) -> Result<OpenedPlayback, DomainError> {
        let (record, account, epoch) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owner_command(&record, key, &account).await?;
        if self
            .slot(&key.window_label.0)
            .is_none_or(|current| !Arc::ptr_eq(&current, &record))
        {
            return Err(DomainError::StaleSession);
        }
        let old_entry = record.current_entry();
        let changes_film = matches!(
            &action,
            PlaybackAction::StepPrev | PlaybackAction::StepNext | PlaybackAction::Select(_)
        );
        let result = match action {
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
                self.flush_progress_now(&record, key, ProgressReason::Pause)
                    .await;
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
                    self.flush_progress_now(&record, key, ProgressReason::Pause)
                        .await;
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
        };
        drop(_command);
        if changes_film
            && let Ok(opened) = &result
            && opened.key != *key
            && let Some(entry) = opened.film.items.get(opened.film.index as usize)
        {
            self.observer.closed(key, &old_entry);
            self.observer.opened(&opened.key, entry);
            self.prefetch_ai_lines(&opened.key, entry);
        }
        result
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
        let Some(stepped) = film::select_entry(&film, target) else {
            return Err(DomainError::InvalidInput);
        };
        if stepped.index == film.index {
            return Ok(Self::snapshot(record));
        }
        let next_entry = stepped.items[stepped.index as usize].clone();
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
        let deadline = crate::shared::retry::sleep_for(PLAYBACK_OPEN_TIMEOUT);
        tokio::pin!(deadline);
        record.abort_subtitle_auto();
        let mut prefetch = SwitchPrefetch::new(self, record, &next_entry.entry_id);
        if let Some(handle) = record.stop_prefetch_for_switch() {
            before_deadline(deadline.as_mut(), async {
                let _ = handle.await;
            })
            .await?;
        }
        let opened = self
            .reopen_inner(record, ctx, stepped, &next_entry, deadline.as_mut())
            .await?;
        prefetch.committed();
        Ok(opened)
    }

    async fn reopen_inner(
        &self,
        record: &Arc<SessionRecord>,
        ctx: &ReopenContext<'_>,
        stepped: FilmQueue,
        next_entry: &MediaEntryRef,
        mut deadline: Pin<&mut Sleep>,
    ) -> Result<OpenedPlayback, DomainError> {
        let key = ctx.key;
        let account = ctx.account;
        let cached = crate::shared::sync::lock(&self.descriptor_cache).get(
            account,
            ctx.epoch,
            &next_entry.entry_id,
        );
        let from_cache = cached.is_some();
        let resume_from_ms = if matches!(
            next_entry.category,
            mypikpak_domain::playback::MediaCategory::Video
                | mypikpak_domain::playback::MediaCategory::Audio
        ) {
            tokio::select! {
                biased;
                _ = deadline.as_mut() => None,
                result = self.history.resume_position_ms(ctx.expected_session_id, &next_entry.entry_id.0) => result,
            }
        } else {
            None
        };
        let mut resolved = self
            .resolve_reopen(
                ctx,
                record,
                next_entry,
                cached,
                resume_from_ms,
                deadline.as_mut(),
            )
            .await?;
        before_deadline(deadline.as_mut(), record.wait_for_retirement()).await?;
        self.check_reopen_owner(record, ctx)?;

        let new_key = record.key_with(key.generation + 1);
        let mut guard = PendingKeyGuard::new(record, new_key.clone());
        let mut start_volume = resolved
            .start
            .as_ref()
            .map(|start| (start.volume, start.muted));
        let mut started_grant = resolved.start.as_ref().map(|start| start.grant.clone());
        let started = self
            .start_controller(next_entry.category, &new_key, resolved.start.take())
            .await;
        if let Err(error) = started {
            if !from_cache || !provisional_start_error(&error) {
                return Err(error);
            }
            drop(guard);
            self.check_reopen_owner(record, ctx)?;
            crate::shared::sync::lock(&self.descriptor_cache).evict_epoch(
                account,
                ctx.epoch,
                &next_entry.entry_id,
            );
            resolved = self
                .resolve_reopen(
                    ctx,
                    record,
                    next_entry,
                    None,
                    resume_from_ms,
                    deadline.as_mut(),
                )
                .await?;
            self.check_reopen_owner(record, ctx)?;
            start_volume = resolved
                .start
                .as_ref()
                .map(|start| (start.volume, start.muted));
            guard = PendingKeyGuard::new(record, new_key.clone());
            started_grant = resolved.start.as_ref().map(|start| start.grant.clone());
            self.start_controller(next_entry.category, &new_key, resolved.start.take())
                .await?;
        }
        let descriptor = resolved.descriptor;
        let selected_variant = resolved.variant;
        let cached_grant = resolved.cached_grant;
        self.diag.switch_started(&key.window_label.0);
        if let Err(kind) = self.still_owned(record) {
            self.release_if_used(next_entry.category, &new_key).await;
            return Err(kind.into_error());
        }
        let was_live = record
            .controller_live
            .swap(uses_controller(next_entry.category), Ordering::AcqRel);
        self.flush_progress_now(record, key, ProgressReason::Switch)
            .await;
        self.history.end_session(key);
        let _ = self
            .history
            .begin_session(new_key.clone(), account, &next_entry.entry_id.0);
        guard.disarm();
        self.commit_and_drain_pending(record, &new_key, true, |core| {
            let film = film::select_entry(&core.film, &next_entry.entry_id).unwrap_or(stepped);
            SessionRecord::apply_step_locked(
                core,
                &new_key,
                film,
                &descriptor,
                selected_variant,
                cached_grant,
                started_grant,
                resume_from_ms,
            );
            if let Some((volume, muted)) = start_volume {
                core.state.volume = volume;
                core.state.muted = muted;
            }
        })
        .await;
        self.diag.switch_committed(&key.window_label.0);
        if was_live {
            self.retire_controller(record, key);
        }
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
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owner_command(&record, key, &account).await?;
        if !record.claim_release() {
            return Err(DomainError::StaleSession);
        }
        {
            let mut windows = crate::shared::sync::lock(&self.windows);
            if windows
                .get(&key.window_label.0)
                .is_some_and(|slot| Arc::ptr_eq(&slot.record, &record))
            {
                windows.remove(&key.window_label.0);
            }
        }
        self.release_controller_locked(&record).await;
        let entry = record.current_entry();
        drop(_command);
        self.observer.closed(key, &entry);
        self.prune_open_gate(&key.window_label.0);
        Ok(())
    }
}
