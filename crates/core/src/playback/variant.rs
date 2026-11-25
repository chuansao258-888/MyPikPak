use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackPhase, SessionKey},
};

use super::{
    MediaStart, PlaybackService, SwitchVariantResult, service::is_blocked_phase,
    session::DomainErrorKind,
};

impl PlaybackService {
    /// M8-R58/M8-R70/M8-R72: switches variant without incrementing generation.
    /// Reads the latest position/tracks after the grant request, emits Buffering
    /// and restored StateChanged events, and falls back without retrying.
    pub async fn switch_variant(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        variant_id: &str,
    ) -> Result<SwitchVariantResult, DomainError> {
        if variant_id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (account, epoch) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        let entry = self.authorize_media_command(&record, key, &account)?;
        let prev_state = record.current_state();
        if is_blocked_phase(prev_state.phase) {
            return Err(DomainError::InvalidInput);
        }
        let selectable = record
            .current_variants()
            .iter()
            .any(|v| v.variant_id == variant_id && v.selectable);
        if !selectable {
            return Err(DomainError::InvalidInput);
        }
        let old_variant_id = prev_state.variant_id.clone().unwrap_or_default();
        if old_variant_id == variant_id {
            return Ok(SwitchVariantResult {
                opened: Self::snapshot(&record),
                fell_back: false,
                to_variant_id: old_variant_id,
            });
        }
        record.set_phase(PlaybackPhase::Buffering);
        self.send_state(&record, key);
        let grant = match self
            .remote
            .refresh(&account, &entry.entry_id, variant_id)
            .await
        {
            Ok(grant) => grant,
            Err(_) => {
                self.still_owned(&record)
                    .map_err(DomainErrorKind::into_error)?;
                if record.restore_phase_if_buffering(prev_state.phase) {
                    self.send_state(&record, key);
                }
                return Ok(SwitchVariantResult {
                    opened: Self::snapshot(&record),
                    fell_back: true,
                    to_variant_id: old_variant_id,
                });
            }
        };
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let latest = record.current_state();
        let start = MediaStart {
            account,
            grant,
            variant_id: variant_id.to_owned(),
            position_ms: latest.position_ms,
            rate: latest.rate,
            volume: latest.volume,
            muted: latest.muted,
            paused: prev_state.phase == PlaybackPhase::Paused,
            audio_track: latest.audio_track,
            subtitle: record.current_subtitle_start(),
        };
        let result = self.controller.switch_variant(key, start).await;
        self.still_owned(&record)
            .map_err(DomainErrorKind::into_error)?;
        match result {
            Ok(()) => {
                record.set_variant(variant_id.to_owned());
                record.set_phase(prev_state.phase);
                self.send_state(&record, key);
                Ok(SwitchVariantResult {
                    opened: Self::snapshot(&record),
                    fell_back: false,
                    to_variant_id: variant_id.to_owned(),
                })
            }
            Err(_) => {
                if record.restore_phase_if_buffering(prev_state.phase) {
                    self.send_state(&record, key);
                }
                Ok(SwitchVariantResult {
                    opened: Self::snapshot(&record),
                    fell_back: true,
                    to_variant_id: old_variant_id,
                })
            }
        }
    }
}
