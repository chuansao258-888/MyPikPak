use mypikpak_domain::{
    error::DomainError,
    playback::{
        PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, ProgressReason,
        SessionKey,
    },
};
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;

use super::PlaybackService;

impl PlaybackService {
    /// The single entry point for controller callbacks (§4): the event must
    /// match the current ownership triple, is applied to the session state,
    /// delivered to the owner and feeds history per M8-R11/M8-R22.
    pub async fn on_media_event(&self, event: PlaybackEvent) {
        let Some(record) = self.slot(&event.session.window_label.0) else {
            self.stale_events
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return;
        };
        let _command = record.command_lock.lock().await;
        // M8-R14/M8A-17: stale generations and released sessions are dropped and counted.
        if !record.holds(&event.session) {
            self.stale_events
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        let key = event.session.clone();
        match event.kind {
            PlaybackEventKind::PositionTick => {
                if let Some(position_ms) = event.position_ms {
                    record.set_position(position_ms);
                }
                record.send_event(event);
                self.record_tick(&record, &key);
            }
            PlaybackEventKind::StateChanged => {
                if let Some(state) = event.state.clone() {
                    record.set_state(state);
                }
                record.send_event(event);
                let reason = match record.current_phase() {
                    PlaybackPhase::Paused => Some(ProgressReason::Pause),
                    PlaybackPhase::Ended => Some(ProgressReason::Ended),
                    _ => None,
                };
                if let Some(reason) = reason {
                    self.flush_progress(&record, &key, reason);
                }
            }
            PlaybackEventKind::Buffering => {
                record.set_phase(PlaybackPhase::Buffering);
                record.send_event(event);
            }
            // Viewer-facing kind; media callbacks never emit it, but it must
            // pass the same ownership checks and delivery path.
            PlaybackEventKind::KeepLongEdge { .. } => record.send_event(event),
            PlaybackEventKind::Closed => {
                record.send_event(event);
                self.flush_progress(&record, &key, ProgressReason::Close);
            }
            PlaybackEventKind::Failed => {
                if let Some(state) = event.state.clone() {
                    record.set_state(state);
                } else {
                    record.set_phase(PlaybackPhase::Failed(PlaybackFailure::LinkExpired));
                }
                record.send_event(event);
                if record.current_phase() == PlaybackPhase::Failed(PlaybackFailure::LinkExpired) {
                    self.reconnect(&record, &key).await;
                }
            }
        }
    }

    pub async fn subscribe_events(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<mpsc::UnboundedReceiver<PlaybackEvent>, DomainError> {
        let (account, _) = self.fence(expected_session_id)?;
        let Some(record) = self.slot(&key.window_label.0) else {
            return Err(DomainError::StaleSession);
        };
        let _command = record.command_lock.lock().await;
        // M8A-17: subscribe checks the account and the full ownership triple.
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        let (sender, receiver) = mpsc::unbounded_channel();
        record.set_subscriber(sender);
        Ok(receiver)
    }

    pub fn stale_event_count(&self) -> u64 {
        self.stale_events.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn record_tick(&self, record: &super::session::SessionRecord, key: &SessionKey) {
        let entry = record.current_entry();
        let (position_ms, duration_ms) = record.position_and_duration();
        // M8-R22: images (duration 0) never reach a resumable write.
        let _ = self.history.record_progress(
            key,
            &entry,
            position_ms,
            duration_ms,
            ProgressReason::Tick,
        );
    }

    /// M8-R25: Failed(LinkExpired) goes through Reconnecting to a refreshed
    /// stream; any failing step returns to Failed(LinkExpired) with the
    /// position kept. M8-R23: the new generation starts before the old one is
    /// released; M8-R24: after the start, a close claim or login change makes
    /// this side release the new generation only.
    async fn reconnect(&self, record: &super::session::SessionRecord, key: &SessionKey) {
        let entry = record.current_entry();
        let variant_id = record
            .current_state()
            .variant_id
            .clone()
            .or_else(|| {
                record
                    .current_variants()
                    .first()
                    .map(|variant| variant.variant_id.clone())
            })
            .unwrap_or_default();
        record.set_phase(PlaybackPhase::Reconnecting);
        self.send_state(record, key);
        let Ok(_grant) = self
            .remote
            .refresh(&record.account, &entry.entry_id, &variant_id)
            .await
        else {
            self.reconnect_failed(record, key);
            return;
        };
        let new_key = record.key_with(key.generation + 1);
        if self
            .start_controller(entry.category, &new_key)
            .await
            .is_err()
        {
            // The old generation is still live and controllable.
            self.reconnect_failed(record, key);
            return;
        }
        if self.still_owned(record).is_err() {
            self.release_if_used(entry.category, &new_key).await;
            return;
        }
        let was_live = record.controller_live.swap(
            super::service::uses_controller(entry.category),
            Ordering::AcqRel,
        );
        if was_live {
            let _ = self.controller.release_once(key).await;
        }
        self.history.end_session(key);
        let _ = self
            .history
            .begin_session(new_key.clone(), &record.account, &entry.entry_id.0);
        record.set_generation(new_key.generation);
        record.set_phase(PlaybackPhase::Playing);
        self.send_state(record, &new_key);
    }

    fn reconnect_failed(&self, record: &super::session::SessionRecord, key: &SessionKey) {
        record.set_phase(PlaybackPhase::Failed(PlaybackFailure::LinkExpired));
        self.send_state(record, key);
    }

    fn send_state(&self, record: &super::session::SessionRecord, key: &SessionKey) {
        record.send_event(PlaybackEvent {
            session: key.clone(),
            kind: PlaybackEventKind::StateChanged,
            state: Some(record.current_state()),
            position_ms: Some(record.position_and_duration().0),
        });
    }
}
