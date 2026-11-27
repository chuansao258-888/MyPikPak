use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackEvent, PlaybackEventKind, SessionKey, ViewerHostAction},
};

use super::PlaybackService;

pub const HOST_ACTION_OPERATION: &str = super::service::STREAM_RESOLVE_OPERATION;

impl PlaybackService {
    /// Forwards a viewer menu action to the desktop sink. The owner triple and
    /// the account are checked first; a non-owner gets StaleSession with zero
    /// sink calls (M8A-18/M8A-19). `KeepLongEdge` is a pure viewer state and is
    /// delivered as an event to the owner instead of being forwarded.
    pub async fn request_host_action(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
        action: ViewerHostAction,
    ) -> Result<bool, DomainError> {
        self.capability.require_enabled(HOST_ACTION_OPERATION)?;
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        // M8-R26: the keep-long-edge toggle carries its value to the viewer.
        if let ViewerHostAction::KeepLongEdge(keep) = &action {
            record.send_event(PlaybackEvent {
                session: record.key(),
                kind: PlaybackEventKind::KeepLongEdge { keep: *keep },
                state: Some(record.current_state()),
                position_ms: Some(record.position_and_duration().0),
                tracks: None,
                film: None,
            });
            return Ok(true);
        }
        let entry = record.current_entry();
        self.host_sink.request(&action, &entry, &record.key()).await
    }

    /// Local-only escape hatch: fenced against the login session, never calls
    /// the media remote or the film source (M8A-18).
    pub async fn open_default_app(
        &self,
        expected_session_id: &str,
        entry_id: EntryId,
    ) -> Result<(), DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.fence(expected_session_id)?;
        self.opener.open(&entry_id).await
    }
}
