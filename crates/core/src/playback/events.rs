use std::sync::atomic::Ordering;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, ProgressReason,
        SessionKey, TrackKind,
    },
};
use tokio::sync::mpsc;

use super::{
    PlaybackService,
    session::{SessionCore, SessionRecord},
};

pub use crate::limits::TICK_THROTTLE_MS;
use crate::limits::{MAX_PENDING_EVENTS, SAI_OBSERVER_POSITION_INTERVAL_MS};

pub(super) struct PendingKeyGuard<'a>(&'a SessionRecord);

impl<'a> PendingKeyGuard<'a> {
    pub(super) fn new(record: &'a SessionRecord, key: SessionKey) -> Self {
        record.set_pending_key(key);
        Self(record)
    }

    pub(super) fn disarm(self) {
        std::mem::forget(self);
    }
}

impl Drop for PendingKeyGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.take_pending_events();
    }
}

impl PlaybackService {
    /// M8-R69/M8-R70: the single entry point for controller callbacks (§4).
    /// Non-reconnect events check the ownership triple under the synchronous
    /// record lock and never wait for `command_lock`. Only `Failed(LinkExpired)`
    /// reconnect acquires `command_lock`, then re-verifies generation and phase.
    pub async fn on_media_event(self: &std::sync::Arc<Self>, event: PlaybackEvent) {
        if let Some(key) = self.dispatch_media_event(event) {
            self.run_reconnect(key).await;
        }
    }

    pub fn dispatch_media_event(
        self: &std::sync::Arc<Self>,
        event: PlaybackEvent,
    ) -> Option<SessionKey> {
        let auto_key = (event.kind == PlaybackEventKind::StateChanged
            && event.state.as_ref().is_some_and(|state| {
                matches!(state.phase, PlaybackPhase::Playing | PlaybackPhase::Paused)
            }))
        .then(|| event.session.clone());
        let reconnect = self.apply_media_event_sync(event);
        if let Some(key) = auto_key {
            self.schedule_subtitle_auto(key);
        }
        reconnect
    }

    /// Synchronously applies the event state change, subscriber delivery, and
    /// history flush in FIFO order. Returns `Some(key)` when `Failed(LinkExpired)`
    /// (M8-R89) or the first `Failed(NetworkFailed)` (PLN-1) requires an
    /// asynchronous reconnect task.
    pub fn apply_media_event_sync(&self, event: PlaybackEvent) -> Option<SessionKey> {
        let Some(record) = self.slot(&event.session.window_label.0) else {
            self.stale_events.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        let key = event.session.clone();
        let (outcome, notification) = {
            let mut core = crate::shared::sync::lock(&record.core);
            let eligible = !record.is_released()
                && core.generation == key.generation
                && record.playback_id == key.playback_id
                && record.window_label == key.window_label;
            let old_buffering = core.observer_buffering;
            let position = event.position_ms;
            let kind = event.kind.clone();
            let outcome = self.apply_media_event_locked(&record, &mut core, event);
            let mut notification = None;
            if eligible {
                let entry = core.film.items[core.film.index as usize].clone();
                if kind == PlaybackEventKind::PositionTick {
                    let now = self.history.clock.now_ms();
                    if let Some(position) = position
                        && core.observer_position_ms.is_none_or(|last| {
                            now.saturating_sub(last) >= SAI_OBSERVER_POSITION_INTERVAL_MS
                        })
                    {
                        core.observer_position_ms = Some(now);
                        notification = Some((entry, Some(position), None));
                    }
                } else if matches!(
                    kind,
                    PlaybackEventKind::Buffering
                        | PlaybackEventKind::StateChanged
                        | PlaybackEventKind::Failed
                ) {
                    let active = core.state.phase == PlaybackPhase::Buffering;
                    if active != old_buffering {
                        core.observer_buffering = active;
                        notification = Some((entry, None, Some(active)));
                    }
                }
            }
            (outcome, notification)
        };
        if let Some((entry, position, buffering)) = notification {
            if let Some(position) = position {
                self.observer.position(&key, &entry, position);
            }
            if let Some(buffering) = buffering {
                self.observer.buffering(&key, &entry, buffering);
            }
        }
        match outcome {
            EventOutcome::Stale => {
                self.stale_events.fetch_add(1, Ordering::Relaxed);
                None
            }
            EventOutcome::None => None,
            EventOutcome::Flush(reason) => {
                self.flush_progress(&record, &key, reason);
                None
            }
            EventOutcome::Reconnect => Some(key),
            EventOutcome::NetworkFailed(reconnect) => {
                // PLN-2: every applied NetworkFailed event evicts the cached
                // descriptor, also when the automatic reconnect is spent.
                self.evict_entry_descriptor(&record);
                reconnect.then_some(key)
            }
        }
    }

    /// Runs the asynchronous reconnect for `key`: the M8-R89 `LinkExpired`
    /// refresh path, or the PLN-1 `NetworkFailed` fresh-link reconnect.
    pub async fn run_reconnect(&self, key: SessionKey) {
        let Some(record) = self.slot(&key.window_label.0) else {
            return;
        };
        let _command = record.command_lock.lock().await;
        if !record.holds(&key) {
            return;
        }
        let changed = match record.current_phase() {
            PlaybackPhase::Failed(PlaybackFailure::LinkExpired) => {
                self.reconnect_locked(&record, &key).await.ok()
            }
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed) => self
                .reconnect_network_failed_locked(&record, &key)
                .await
                .ok(),
            _ => None,
        };
        let entry = changed.as_ref().map(|_| record.current_entry());
        drop(_command);
        if let (Some(new_key), Some(entry)) = (changed, entry) {
            self.observer.generation_changed(&new_key, &entry);
        }
    }

    pub(super) async fn commit_and_drain_pending<F>(
        &self,
        record: &SessionRecord,
        new_key: &SessionKey,
        allow_reconnect: bool,
        mutate_core: F,
    ) where
        F: FnOnce(&mut SessionCore),
    {
        let outcomes: Vec<(SessionKey, EventOutcome)> = {
            let mut core = crate::shared::sync::lock(&record.core);
            mutate_core(&mut core);
            core.pending_key = None;
            let pending = std::mem::take(&mut core.pending_events);
            pending
                .into_iter()
                .map(|ev| {
                    let k = ev.session.clone();
                    let o = self.apply_media_event_locked(record, &mut core, ev);
                    (k, o)
                })
                .collect()
        };
        let mut do_reconnect = false;
        for (ev_key, outcome) in outcomes {
            match outcome {
                EventOutcome::Flush(reason) => {
                    self.flush_progress_now(record, &ev_key, reason).await
                }
                EventOutcome::NetworkFailed(reconnect) => {
                    self.evict_entry_descriptor(record);
                    if reconnect && allow_reconnect {
                        do_reconnect = true;
                    }
                }
                EventOutcome::Reconnect if allow_reconnect => do_reconnect = true,
                EventOutcome::Stale | EventOutcome::None | EventOutcome::Reconnect => {}
            }
        }
        if do_reconnect && record.holds(new_key) {
            match record.current_phase() {
                PlaybackPhase::Failed(PlaybackFailure::LinkExpired) => {
                    let _ = Box::pin(self.reconnect_locked(record, new_key)).await;
                }
                PlaybackPhase::Failed(PlaybackFailure::NetworkFailed) => {
                    let _ = Box::pin(self.reconnect_network_failed_locked(record, new_key)).await;
                }
                _ => {}
            }
        }
    }

    fn apply_media_event_locked(
        &self,
        record: &SessionRecord,
        core: &mut SessionCore,
        event: PlaybackEvent,
    ) -> EventOutcome {
        let now_ms = self.history.clock.now_ms();
        let key_matches = !record.is_released()
            && core.generation == event.session.generation
            && record.playback_id == event.session.playback_id
            && record.window_label == event.session.window_label;
        if !key_matches {
            if !record.is_released() && core.pending_key.as_ref() == Some(&event.session) {
                push_pending_event(&mut core.pending_events, event);
                return EventOutcome::None;
            }
            return EventOutcome::Stale;
        }
        let mut outcome = EventOutcome::None;
        match event.kind {
            PlaybackEventKind::PositionTick => {
                if let Some(position_ms) = event.position_ms {
                    core.state.position_ms = position_ms;
                    core.note_played_to(position_ms);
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
                    if !incoming.tracks.is_empty() {
                        core.state.tracks.clone_from(&incoming.tracks);
                    }
                }
                let merged = PlaybackEvent {
                    session: event.session,
                    kind: PlaybackEventKind::StateChanged,
                    state: Some(core.state.clone()),
                    position_ms: event.position_ms.or(Some(core.state.position_ms)),
                    tracks: None,
                    film: None,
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
                    let controller_selected_external =
                        s.subtitle_track.as_ref().is_some_and(|id| {
                            core.state.tracks.iter().any(|track| {
                                track.track_id == *id
                                    && track.kind == TrackKind::Subtitle
                                    && !track.embedded
                            })
                        });
                    let core_selected_grant =
                        core.state.subtitle_track.as_ref().is_some_and(|id| {
                            core.subtitle_grants
                                .iter()
                                .any(|grant| grant.grant_id == *id)
                        });
                    if !(controller_selected_external && core_selected_grant) {
                        core.state.subtitle_track.clone_from(&s.subtitle_track);
                    }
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
                    film: None,
                };
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(updated);
                }
            }
            PlaybackEventKind::KeepLongEdge { .. }
            | PlaybackEventKind::FilmChanged
            | PlaybackEventKind::SubtitleAutoSelected { .. }
            | PlaybackEventKind::SubtitleCandidatesChanged => {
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
                    film: None,
                };
                if let Some(ref sender) = core.subscriber {
                    let _ = sender.send(merged);
                }
                outcome = match core.state.phase {
                    PlaybackPhase::Failed(PlaybackFailure::LinkExpired) => {
                        if core.take_automatic_reconnect() {
                            EventOutcome::Reconnect
                        } else {
                            EventOutcome::None
                        }
                    }
                    PlaybackPhase::Failed(PlaybackFailure::NetworkFailed) => {
                        EventOutcome::NetworkFailed(core.take_automatic_reconnect())
                    }
                    _ => EventOutcome::None,
                };
            }
        }
        outcome
    }

    pub async fn subscribe_events(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<mpsc::UnboundedReceiver<PlaybackEvent>, DomainError> {
        let (record, account, _) = self.command_target(key, expected_session_id)?;
        let _command = self.lock_owner_command(&record, key, &account).await?;
        let (sender, receiver) = mpsc::unbounded_channel();
        record.set_subscriber(sender);
        Ok(receiver)
    }

    pub fn stale_event_count(&self) -> u64 {
        self.stale_events.load(Ordering::Relaxed)
    }
}

pub(super) enum EventOutcome {
    Stale,
    None,
    Flush(ProgressReason),
    Reconnect,
    /// The applied event is `Failed(NetworkFailed)`; the flag says whether
    /// the one-shot automatic reconnect still runs.
    NetworkFailed(bool),
}

fn is_critical_pending(event: &PlaybackEvent) -> bool {
    event.kind == PlaybackEventKind::Failed
        || (event.kind == PlaybackEventKind::StateChanged
            && event
                .state
                .as_ref()
                .is_some_and(|s| s.phase == PlaybackPhase::Ended))
}

fn push_pending_event(pending: &mut Vec<PlaybackEvent>, event: PlaybackEvent) {
    if event.kind == PlaybackEventKind::PositionTick {
        pending.retain(|e| e.kind != PlaybackEventKind::PositionTick);
    } else if pending.len() >= MAX_PENDING_EVENTS {
        if let Some(idx) = pending.iter().position(|e| !is_critical_pending(e)) {
            pending.remove(idx);
        } else if is_critical_pending(&event) {
            pending.remove(0);
        } else {
            return;
        }
    }
    pending.push(event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::playback::{PlaybackId, PlaybackState, WindowLabel};

    fn mk_ev(
        kind: PlaybackEventKind,
        phase: Option<PlaybackPhase>,
        pos: Option<u64>,
    ) -> PlaybackEvent {
        PlaybackEvent {
            session: SessionKey {
                playback_id: PlaybackId("pb-1".into()),
                window_label: WindowLabel("w-1".into()),
                generation: 2,
            },
            kind,
            state: phase.map(|p| PlaybackState {
                phase: p,
                ..Default::default()
            }),
            position_ms: pos,
            tracks: None,
            film: None,
        }
    }

    #[test]
    fn pending_buffer_collapses_ticks_and_preserves_failed_and_ended() {
        let mut buf = Vec::new();
        for i in 1..=200_u64 {
            push_pending_event(
                &mut buf,
                mk_ev(PlaybackEventKind::PositionTick, None, Some(i)),
            );
        }
        assert_eq!(buf.len(), 1);
        assert_eq!(buf[0].position_ms, Some(200));

        buf.clear();
        for i in 1..=30_u64 {
            push_pending_event(
                &mut buf,
                mk_ev(
                    PlaybackEventKind::StateChanged,
                    Some(PlaybackPhase::Playing),
                    Some(i),
                ),
            );
        }
        push_pending_event(&mut buf, mk_ev(PlaybackEventKind::Failed, None, Some(999)));
        push_pending_event(
            &mut buf,
            mk_ev(
                PlaybackEventKind::StateChanged,
                Some(PlaybackPhase::Ended),
                Some(1000),
            ),
        );
        for i in 31..=200_u64 {
            push_pending_event(
                &mut buf,
                mk_ev(
                    PlaybackEventKind::StateChanged,
                    Some(PlaybackPhase::Playing),
                    Some(i),
                ),
            );
        }
        assert_eq!(buf.len(), MAX_PENDING_EVENTS);
        assert!(buf.iter().any(|e| e.kind == PlaybackEventKind::Failed));
        assert!(buf.iter().any(|e| {
            e.state
                .as_ref()
                .is_some_and(|s| s.phase == PlaybackPhase::Ended)
        }));
        assert_eq!(buf.last().and_then(|e| e.position_ms), Some(200));
    }
}
