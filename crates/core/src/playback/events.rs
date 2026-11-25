use std::sync::atomic::Ordering;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, ProgressReason,
        SessionKey, TrackKind,
    },
};
use tokio::sync::mpsc;

use super::{PlaybackService, session::SessionRecord};

pub const TICK_THROTTLE_MS: i64 = 250;

impl PlaybackService {
    /// M8-R69/M8-R70: the single entry point for controller callbacks (§4).
    /// Non-reconnect events check the ownership triple under the synchronous
    /// record lock and never wait for `command_lock`. Only `Failed(LinkExpired)`
    /// reconnect acquires `command_lock`, then re-verifies generation and phase.
    pub async fn on_media_event(&self, event: PlaybackEvent) {
        let Some(record) = self.slot(&event.session.window_label.0) else {
            self.stale_events.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let key = event.session.clone();
        let outcome = self.apply_media_event(&record, event);
        match outcome {
            EventOutcome::Stale => {
                self.stale_events.fetch_add(1, Ordering::Relaxed);
            }
            EventOutcome::None => {}
            EventOutcome::Flush(reason) => {
                self.flush_progress(&record, &key, reason);
            }
            EventOutcome::Reconnect => {
                let _command = record.command_lock.lock().await;
                if !record.holds(&key)
                    || record.current_phase() != PlaybackPhase::Failed(PlaybackFailure::LinkExpired)
                {
                    return;
                }
                let _ = self.reconnect_locked(&record, &key).await;
            }
        }
    }

    fn apply_media_event(&self, record: &SessionRecord, event: PlaybackEvent) -> EventOutcome {
        let now_ms = self.history.now_ms();
        let mut core = record.core.lock().unwrap();
        let key_matches = !record.is_released()
            && core.generation == event.session.generation
            && record.playback_id == event.session.playback_id
            && record.window_label == event.session.window_label;
        if !key_matches {
            return EventOutcome::Stale;
        }
        let mut outcome = EventOutcome::None;
        match event.kind {
            PlaybackEventKind::PositionTick => {
                if let Some(position_ms) = event.position_ms {
                    core.state.position_ms = position_ms;
                }
                let due = core
                    .last_tick_emit_ms
                    .map(|last| now_ms.saturating_sub(last) >= TICK_THROTTLE_MS)
                    .unwrap_or(true);
                if due {
                    core.last_tick_emit_ms = Some(now_ms);
                    if let Some(ref sender) = core.subscriber {
                        let _ = sender.send(event);
                    }
                }
                outcome = EventOutcome::Flush(ProgressReason::Tick);
            }
            PlaybackEventKind::StateChanged => {
                if let Some(ref incoming) = event.state {
                    core.state.phase = incoming.phase;
                    core.state.position_ms = incoming.position_ms;
                    core.state.duration_ms = incoming.duration_ms;
                }
                let merged = PlaybackEvent {
                    session: event.session,
                    kind: PlaybackEventKind::StateChanged,
                    state: Some(core.state.clone()),
                    position_ms: event.position_ms.or(Some(core.state.position_ms)),
                    tracks: None,
                };
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(merged);
                }
                outcome = match core.state.phase {
                    PlaybackPhase::Paused => EventOutcome::Flush(ProgressReason::Pause),
                    PlaybackPhase::Ended => EventOutcome::Flush(ProgressReason::Ended),
                    _ => EventOutcome::None,
                };
            }
            PlaybackEventKind::Buffering => {
                core.state.phase = PlaybackPhase::Buffering;
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(event);
                }
            }
            PlaybackEventKind::TracksChanged => {
                if let Some(tracks) = event
                    .tracks
                    .or_else(|| event.state.as_ref().map(|s| s.tracks.clone()))
                {
                    core.state.tracks = tracks;
                }
                if let Some(ref s) = event.state {
                    core.state.audio_track = s.audio_track.clone();
                    core.state.subtitle_track = s.subtitle_track.clone();
                } else {
                    if let Some(ref audio) = core.state.audio_track
                        && !core
                            .state
                            .tracks
                            .iter()
                            .any(|t| t.track_id == *audio && t.kind == TrackKind::Audio)
                    {
                        core.state.audio_track = None;
                    }
                    if let Some(ref sub) = core.state.subtitle_track {
                        let in_tracks = core
                            .state
                            .tracks
                            .iter()
                            .any(|t| t.track_id == *sub && t.kind == TrackKind::Subtitle);
                        let in_grants = core.subtitle_grants.iter().any(|g| g.grant_id == *sub);
                        if !in_tracks && !in_grants {
                            core.state.subtitle_track = None;
                        }
                    }
                }
                let updated = PlaybackEvent {
                    session: event.session,
                    kind: PlaybackEventKind::TracksChanged,
                    state: Some(core.state.clone()),
                    position_ms: event.position_ms,
                    tracks: Some(core.state.tracks.clone()),
                };
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(updated);
                }
            }
            PlaybackEventKind::KeepLongEdge { .. } => {
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(event);
                }
            }
            PlaybackEventKind::Closed => {
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(event);
                }
                outcome = EventOutcome::Flush(ProgressReason::Close);
            }
            PlaybackEventKind::Failed => {
                if let Some(ref incoming) = event.state {
                    core.state.phase = incoming.phase;
                    core.state.position_ms = incoming.position_ms;
                    core.state.duration_ms = incoming.duration_ms;
                } else {
                    core.state.phase = PlaybackPhase::Failed(PlaybackFailure::LinkExpired);
                }
                let merged = PlaybackEvent {
                    session: event.session,
                    kind: PlaybackEventKind::Failed,
                    state: Some(core.state.clone()),
                    position_ms: event.position_ms,
                    tracks: None,
                };
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(merged);
                }
                if core.state.phase == PlaybackPhase::Failed(PlaybackFailure::LinkExpired) {
                    outcome = EventOutcome::Reconnect;
                }
            }
        }
        outcome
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
        if !record.holds(key) || !Self::owns(&record, &account) {
            return Err(DomainError::StaleSession);
        }
        let (sender, receiver) = mpsc::unbounded_channel();
        record.set_subscriber(sender);
        Ok(receiver)
    }

    pub fn stale_event_count(&self) -> u64 {
        self.stale_events.load(Ordering::Relaxed)
    }
}

enum EventOutcome {
    Stale,
    None,
    Flush(ProgressReason),
    Reconnect,
}
