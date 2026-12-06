use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackPhase, PlaybackRate, ProgressReason, SessionKey},
};

use super::{OpenedPlayback, PlaybackService, service::is_blocked_phase, session::DomainErrorKind};

impl PlaybackService {
    /// M8-R57/M8-R72: seek within `[0, duration_ms]` (or `0` when duration is unknown);
    /// blocked in Loading/Reconnecting/Failed; serialized by the session command lock;
    /// Ended transitions to Paused; writes history immediately.
    pub async fn seek(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        target_ms: u64,
    ) -> Result<OpenedPlayback, DomainError> {
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        self.authorize_media_command(&record, key, &account)?;
        if is_blocked_phase(record.current_phase()) {
            return Err(DomainError::InvalidInput);
        }
        let (_, duration_ms) = record.position_and_duration();
        if (duration_ms == 0 && target_ms > 0) || (duration_ms > 0 && target_ms > duration_ms) {
            return Err(DomainError::InvalidInput);
        }
        self.controller.seek(key, target_ms).await?;
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        record.set_position(target_ms);
        if record.current_phase() == PlaybackPhase::Ended {
            record.set_phase(PlaybackPhase::Paused);
        }
        self.flush_progress_now(&record, key, ProgressReason::Seek)
            .await;
        Ok(Self::snapshot(&record))
    }

    pub async fn set_rate(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        rate: PlaybackRate,
    ) -> Result<OpenedPlayback, DomainError> {
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        self.authorize_media_command(&record, key, &account)?;
        self.controller.set_rate(key, rate).await?;
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        record.set_rate(rate);
        Ok(Self::snapshot(&record))
    }

    pub async fn set_volume(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        volume: u8,
        muted: bool,
    ) -> Result<OpenedPlayback, DomainError> {
        if volume > 100 {
            return Err(DomainError::InvalidInput);
        }
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        self.authorize_media_command(&record, key, &account)?;
        self.controller.set_volume(key, volume, muted).await?;
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        record.set_volume(volume, muted);
        self.volume_preference.set(volume, muted);
        Ok(Self::snapshot(&record))
    }
}
