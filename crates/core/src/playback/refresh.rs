use std::sync::atomic::Ordering;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        ExternalPlayer, MediaEntryRef, PlaybackEvent, PlaybackEventKind, PlaybackFailure,
        PlaybackPhase, PlaybackState, SessionKey, StreamGrant,
    },
};

use super::{
    MediaStart, OpenedPlayback, PlaybackService, STREAM_REFRESH_OPERATION,
    events::PendingKeyGuard,
    reopen_resolve::before_deadline,
    service::uses_controller,
    session::{DomainErrorKind, SessionRecord},
};

fn reconnect_variant_id(record: &SessionRecord, state: &PlaybackState) -> String {
    state
        .variant_id
        .clone()
        .or_else(|| {
            record
                .current_variants()
                .first()
                .map(|variant| variant.variant_id.clone())
        })
        .unwrap_or_default()
}

impl PlaybackService {
    /// M8-R60: manual stream refresh, allowed in `Failed(LinkExpired)` (fresh
    /// grant) or `Failed(NetworkFailed)` (PLN-1 fresh-link reconnect).
    /// Runs the same M8-R25 path as automatic reconnect and returns a new key.
    pub async fn refresh_stream(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<OpenedPlayback, DomainError> {
        self.capability.require_enabled(STREAM_REFRESH_OPERATION)?;
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_command(&record, key, &account).await?;
        let result = match record.current_phase() {
            PlaybackPhase::Failed(PlaybackFailure::LinkExpired) => {
                self.evict_entry_descriptor(&record);
                self.reconnect_locked(&record, key).await?;
                Ok(Self::snapshot(&record))
            }
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed) => {
                self.reconnect_network_failed_locked(&record, key).await?;
                Ok(Self::snapshot(&record))
            }
            _ => Err(DomainError::InvalidInput),
        };
        let entry = result.as_ref().ok().map(|_| record.current_entry());
        drop(_command);
        if let (Ok(opened), Some(entry)) = (&result, entry) {
            self.observer.generation_changed(&opened.key, &entry);
        }
        result
    }

    /// PLN-1: manual retry from the network failure card (fresh link, current
    /// position); only allowed in `Failed(NetworkFailed)`.
    // reuse-ignore: public card-retry entry (lock + phase precondition); run_reconnect is the event-pump reconnect driver
    pub async fn reconnect_stream(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<OpenedPlayback, DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_command(&record, key, &account).await?;
        if record.current_phase() != PlaybackPhase::Failed(PlaybackFailure::NetworkFailed) {
            return Err(DomainError::InvalidInput);
        }
        self.reconnect_network_failed_locked(&record, key).await?;
        let opened = Self::snapshot(&record);
        let entry = record.current_entry();
        drop(_command);
        self.observer.generation_changed(&opened.key, &entry);
        Ok(opened)
    }

    /// M8-R25/M8-R60/M8-R72 shared reconnect path; caller holds `record.command_lock`.
    pub(super) async fn reconnect_locked(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
    ) -> Result<SessionKey, DomainError> {
        let entry = record.current_entry();
        let state = record.current_state();
        let variant_id = reconnect_variant_id(record, &state);
        self.enter_reconnecting(record, key);
        let grant = match self
            .remote
            .refresh(&record.account, &entry.entry_id, &variant_id)
            .await
        {
            Ok(grant) => grant,
            Err(error) => {
                self.still_owned(record)
                    .map_err(DomainErrorKind::into_error)?;
                self.reconnect_failed(record, key);
                return Err(error);
            }
        };
        self.start_reconnect_locked(record, key, grant, PlaybackFailure::LinkExpired)
            .await
    }

    /// PLN-1: one NetworkFailed reconnect (automatic or card retry). Evicts
    /// the cached descriptor, asks for a fresh link of the same variant, falls
    /// back to the old grant once, then continues with
    /// `start_reconnect_locked`.
    pub(super) async fn reconnect_network_failed_locked(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
    ) -> Result<SessionKey, DomainError> {
        let entry = record.current_entry();
        let old_grant = record.active_grant();
        let variant_id = reconnect_variant_id(record, &record.current_state());
        self.evict_entry_descriptor(record);
        self.enter_reconnecting(record, key);
        let fresh = self
            .request_reconnect_link(record, &entry, &variant_id)
            .await;
        self.still_owned(record)
            .map_err(DomainErrorKind::into_error)?;
        let Some(grant) = fresh.or(old_grant) else {
            self.reconnect_failed_as(record, key, PlaybackFailure::NetworkFailed);
            return Err(DomainError::InvalidInput);
        };
        self.start_reconnect_locked(record, key, grant, PlaybackFailure::NetworkFailed)
            .await
    }

    async fn request_reconnect_link(
        &self,
        record: &SessionRecord,
        entry: &MediaEntryRef,
        variant_id: &str,
    ) -> Option<StreamGrant> {
        if self
            .capability
            .require_enabled(STREAM_REFRESH_OPERATION)
            .is_err()
        {
            return None;
        }
        let deadline = crate::shared::retry::sleep_for(std::time::Duration::from_millis(
            crate::limits::PLAYBACK_RECONNECT_LINK_TIMEOUT_MS,
        ));
        tokio::pin!(deadline);
        before_deadline(
            deadline.as_mut(),
            self.remote
                .refresh(&record.account, &entry.entry_id, variant_id),
        )
        .await
        .ok()?
        .ok()
    }

    fn enter_reconnecting(&self, record: &SessionRecord, key: &SessionKey) {
        record.set_phase(PlaybackPhase::Reconnecting);
        self.send_state(record, key);
    }

    /// The descriptor cache is a leaf lock: no caller holds it while taking a
    /// session core lock.
    pub(super) fn evict_entry_descriptor(&self, record: &SessionRecord) {
        let entry_id = record.current_entry().entry_id;
        crate::shared::sync::lock(&self.descriptor_cache).evict(&record.account, &entry_id);
    }

    // reuse-ignore: reconnect generation handoff (key identity kept, old generation released, history session restart) differs from reopen_inner
    async fn start_reconnect_locked(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        grant: StreamGrant,
        failure: PlaybackFailure,
    ) -> Result<SessionKey, DomainError> {
        let entry = record.current_entry();
        let state = record.current_state();
        let variant_id = reconnect_variant_id(record, &state);
        let new_key = record.key_with(key.generation + 1);
        let subtitle = record.current_subtitle_start();
        let grant_for_record = grant.clone();
        let start = MediaStart {
            account: record.account.clone(),
            grant,
            variant_id,
            position_ms: state.position_ms,
            rate: state.rate,
            volume: state.volume,
            muted: state.muted,
            paused: false,
            audio_track: state.audio_track,
            subtitle,
        };
        let guard = PendingKeyGuard::new(record, new_key.clone());
        if let Err(error) = self
            .start_controller(entry.category, &new_key, Some(start))
            .await
        {
            drop(guard);
            self.still_owned(record)
                .map_err(DomainErrorKind::into_error)?;
            self.reconnect_failed_as(record, key, failure);
            return Err(error);
        }
        if let Err(kind) = self.still_owned(record) {
            self.release_if_used(entry.category, &new_key).await;
            return Err(kind.into_error());
        }
        let was_live = record
            .controller_live
            .swap(uses_controller(entry.category), Ordering::AcqRel);
        if was_live {
            let _ = self.controller.release_once(key).await;
        }
        self.history.end_session(key);
        let _ = self
            .history
            .begin_session(new_key.clone(), &record.account, &entry.entry_id.0);
        record.set_active_grant(grant_for_record);
        guard.disarm();
        self.commit_and_drain_pending(record, &new_key, false, |core| {
            SessionRecord::apply_reconnect_locked(core, new_key.generation);
        })
        .await;
        self.send_state(record, &new_key);
        Ok(new_key)
    }

    pub(super) fn reconnect_failed(&self, record: &SessionRecord, key: &SessionKey) {
        self.reconnect_failed_as(record, key, PlaybackFailure::LinkExpired);
    }

    pub(super) fn reconnect_failed_as(
        &self,
        record: &SessionRecord,
        key: &SessionKey,
        failure: PlaybackFailure,
    ) {
        record.set_phase(PlaybackPhase::Failed(failure));
        self.send_state(record, key);
    }

    pub(super) fn send_state(&self, record: &SessionRecord, key: &SessionKey) {
        record.send_event(PlaybackEvent {
            session: key.clone(),
            kind: PlaybackEventKind::StateChanged,
            state: Some(record.current_state()),
            position_ms: Some(record.position_and_duration().0),
            tracks: None,
            film: None,
        });
    }

    /// M8-R61/M8-R72: checks the ownership triple and returns an empty list when
    /// no external launcher port is wired.
    pub async fn list_external_players(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<Vec<ExternalPlayer>, DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        self.require_owner(&record, key, &account)?;
        match &self.external_launcher {
            Some(launcher) => launcher.list().await,
            None => Ok(Vec::new()),
        }
    }

    /// M8-R61: launches an external player for an active media session.
    pub async fn launch_external_player(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        app_id: &str,
    ) -> Result<(), DomainError> {
        super::service::require_non_empty(app_id)?;
        let (record, account, epoch) = self.command_target(key, expected_session_id)?;
        let (_command, entry) = self.lock_entry_command(&record, key, &account).await?;
        let launcher = self
            .external_launcher
            .as_ref()
            .ok_or(DomainError::InvalidInput)?;
        let players = launcher.list().await?;
        if !players.iter().any(|p| p.app_id == app_id) {
            return Err(DomainError::InvalidInput);
        }
        let variant_id = record.current_state().variant_id.unwrap_or_default();
        let grant = self
            .remote
            .refresh(&account, &entry.entry_id, &variant_id)
            .await?;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        if !record.holds(key) {
            return Err(DomainError::StaleSession);
        }
        launcher.launch(app_id, &entry, grant).await
    }
}
