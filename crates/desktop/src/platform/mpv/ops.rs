//! `MediaSessionController` trait implementation for `MpvController` (M8-R79..R90).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mypikpak_core::playback::{
    MediaSessionController, MediaStart, PinFuture, PlaybackDiag, SubtitleSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackRate, SessionKey, TrackKind},
};

use super::controller::MpvController;
use super::events::EventTrackState;
use super::player::Player;
use super::subtitle_fs::{
    cleanup_retired_files, cleanup_temp_files, replace_subtitle_file, write_private_subtitle_file,
};
use super::swap::{
    MPV_COMMAND_TIMEOUT, SessionSlot, handoff_older_sync, map_cmd_err, set_audio_silence,
    start_and_wait_sync, switch_candidate_sync,
};
use crate::limits::MPV_MAX_RELEASED_KEYS;

impl MediaSessionController for MpvController {
    fn start<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        let key = key.clone();
        Box::pin(async move {
            {
                let guard = mypikpak_core::sync::lock(&self.sessions);
                if guard.contains_key(&(key.window_label.0.clone(), key.generation)) {
                    return Err(DomainError::StaleSession);
                }
            }
            {
                let rel = mypikpak_core::sync::lock(&self.released_keys);
                let k = (
                    key.playback_id.0.clone(),
                    key.window_label.0.clone(),
                    key.generation,
                );
                if rel.contains(&k) {
                    return Err(DomainError::StaleSession);
                }
            }
            let resolved = self.resolver.resolve_stream(&start.account, &start.grant)?;
            let Some(wid) = (self.wid_lookup)(&key.window_label.0) else {
                let stream_id = resolved.stream_id.clone();
                mypikpak_core::sync::lock(&self.sessions).insert(
                    (key.window_label.0.clone(), key.generation),
                    SessionSlot {
                        player: None,
                        forward_enabled: Arc::new(AtomicBool::new(false)),
                        track_state: Arc::new(Mutex::new(EventTrackState::default())),
                        pending: Some((key.clone(), start, resolved)),
                        stream_id,
                        temp_subtitles: Default::default(),
                        retired_subtitles: Vec::new(),
                        released: false,
                        timer_handle: None,
                        silence_active: true,
                        silence_lock: Arc::new(Mutex::new(())),
                    },
                );
                return Ok(());
            };

            let has_older = mypikpak_core::sync::lock(&self.sessions)
                .iter()
                .any(|((w, g), s)| w == &key.window_label.0 && *g != key.generation && !s.released);
            let inputs_stream_id = resolved.stream_id.clone();
            let inputs = self.player_inputs(&key, resolved.stream_id.clone());
            let start_c = start.clone();
            let resolved_url = resolved.url;
            let (player, fwd, track_state, mut temp_subs, _) =
                mypikpak_core::tasks::spawn_blocking(move || {
                    start_and_wait_sync(
                        inputs.api,
                        inputs.allow_file,
                        inputs.ao_null,
                        inputs.sink,
                        &inputs.key,
                        wid,
                        &start_c,
                        &resolved_url,
                        inputs.stream_id,
                        inputs.failure_lookup,
                        has_older,
                        inputs.observer,
                        inputs.reveal,
                        &inputs.proxy_option,
                    )
                })
                .await
                .map_err(|_| DomainError::DriveNotFound)??;

            if has_older {
                let older: Vec<(Arc<Player>, Arc<AtomicBool>)> =
                    mypikpak_core::sync::lock(&self.sessions)
                        .iter()
                        .filter(|((w, g), s)| {
                            w == &key.window_label.0 && *g != key.generation && !s.released
                        })
                        .filter_map(|(_, s)| {
                            s.player
                                .as_ref()
                                .map(|p| (p.clone(), s.forward_enabled.clone()))
                        })
                        .collect();
                let (p_swap, fwd_swap, ts_swap, sink_swap, k_swap) = (
                    player.clone(),
                    fwd.clone(),
                    track_state.clone(),
                    self.event_sink.clone(),
                    key.clone(),
                );
                mypikpak_core::tasks::spawn_blocking(move || {
                    handoff_older_sync(
                        older,
                        &sink_swap,
                        &k_swap,
                        &p_swap,
                        &fwd_swap,
                        &ts_swap,
                        start.muted,
                        start.paused,
                    );
                })
                .await
                .map_err(|_| DomainError::DriveNotFound)?;
            }

            let stale = {
                let mut guard = mypikpak_core::sync::lock(&self.sessions);
                if guard
                    .get(&(key.window_label.0.clone(), key.generation))
                    .is_some_and(|s| s.released)
                {
                    true
                } else {
                    guard.insert(
                        (key.window_label.0.clone(), key.generation),
                        SessionSlot {
                            player: Some(player.clone()),
                            forward_enabled: fwd,
                            track_state,
                            pending: None,
                            stream_id: inputs_stream_id,
                            temp_subtitles: std::mem::take(&mut temp_subs),
                            retired_subtitles: Vec::new(),
                            released: false,
                            timer_handle: None,
                            silence_active: true,
                            silence_lock: Arc::new(Mutex::new(())),
                        },
                    );
                    false
                }
            };
            if stale {
                Self::discard_player(player, temp_subs, Vec::new()).await;
                return Err(DomainError::StaleSession);
            }
            if start.paused
                && let Ok(rt) = tokio::runtime::Handle::try_current()
            {
                Self::sync_pause_slot(
                    &self.sessions,
                    &self.clock,
                    &self.active_timers,
                    &rt,
                    &key,
                    true,
                );
            }
            Ok(())
        })
    }

    fn play<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        let key = key.clone();
        Box::pin(async move {
            let (player, reenable, slock) = {
                let mut guard = mypikpak_core::sync::lock(&self.sessions);
                let slot = guard
                    .get_mut(&(key.window_label.0.clone(), key.generation))
                    .filter(|s| !s.released)
                    .ok_or(DomainError::StaleSession)?;
                slot.timer_handle = None;
                let reenable = !slot.silence_active;
                slot.silence_active = true;
                (
                    slot.player.clone().ok_or(DomainError::InvalidInput)?,
                    reenable,
                    slot.silence_lock.clone(),
                )
            };
            let sessions = self.sessions.clone();
            let map_key = (key.window_label.0.clone(), key.generation);
            mypikpak_core::tasks::spawn_blocking(move || {
                if reenable {
                    let _guard = mypikpak_core::sync::lock(&slock);
                    let still_active = mypikpak_core::sync::lock(&sessions)
                        .get(&map_key)
                        .is_some_and(|sl| !sl.released && sl.silence_active);
                    if still_active {
                        set_audio_silence(&player, true);
                    }
                }
                player
                    .set_property_string("pause", "no")
                    .map_err(map_cmd_err)
            })
            .await
            .map_err(|_| DomainError::DriveNotFound)?
        })
    }

    fn pause<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.set_prop(key, "pause", "yes".into())
    }

    fn seek<'a>(
        &'a self,
        key: &'a SessionKey,
        position_ms: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        if let Ok((_, _, track_state)) = self.live_player(key) {
            mypikpak_core::sync::lock(&track_state).set_seek_target(position_ms);
        }
        self.run_on_live_player(key, move |player| {
            player
                .seek_exact(position_ms, MPV_COMMAND_TIMEOUT)
                .map_err(map_cmd_err)
        })
    }

    fn set_rate<'a>(
        &'a self,
        key: &'a SessionKey,
        rate: PlaybackRate,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.set_prop(
            key,
            "speed",
            format!("{:.2}", rate.millis() as f64 / 1000.0),
        )
    }

    fn set_volume<'a>(
        &'a self,
        key: &'a SessionKey,
        volume: u8,
        muted: bool,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.run_on_live_player(key, move |player| {
            player
                .set_property_string("volume", &volume.min(100).to_string())
                .map_err(map_cmd_err)?;
            player
                .set_property_string("mute", if muted { "yes" } else { "no" })
                .map_err(map_cmd_err)
        })
    }

    fn select_track<'a>(
        &'a self,
        key: &'a SessionKey,
        kind: TrackKind,
        track_id: Option<&'a str>,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        let prop = match kind {
            TrackKind::Audio => "aid",
            TrackKind::Subtitle => "sid",
        };
        self.set_prop(key, prop, track_id.unwrap_or("no").to_owned())
    }

    fn load_subtitle<'a>(
        &'a self,
        key: &'a SessionKey,
        source: SubtitleSource,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        let key = key.clone();
        Box::pin(async move {
            let (player, _, _) = self.live_player(&key)?;
            let path = write_private_subtitle_file(&source)?;
            let path_str = path.to_string_lossy().into_owned();
            let res = mypikpak_core::tasks::spawn_blocking(move || {
                player.command_async(&["sub-add", &path_str, "select"], MPV_COMMAND_TIMEOUT)
            })
            .await
            .map_err(|_| DomainError::SubtitleUnavailable)?;
            if res.is_err() {
                let _ = std::fs::remove_file(&path);
                return Err(DomainError::SubtitleUnavailable);
            }
            let mut guard = mypikpak_core::sync::lock(&self.sessions);
            if let Some(slot) = guard.get_mut(&(key.window_label.0.clone(), key.generation))
                && !slot.released
            {
                slot.insert_temp_subtitle(source.grant_id, path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
            Ok(())
        })
    }

    fn update_subtitle<'a>(
        &'a self,
        key: &'a SessionKey,
        grant: &'a str,
        text: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            let (player, _, _) = self.live_player(key)?;
            let path = {
                let sessions = mypikpak_core::sync::lock(&self.sessions);
                sessions
                    .get(&(key.window_label.0.clone(), key.generation))
                    .and_then(|slot| slot.temp_subtitles.get(grant))
                    .cloned()
                    .ok_or(DomainError::SubtitleUnavailable)?
            };
            replace_subtitle_file(&path, text).await?;
            mypikpak_core::tasks::spawn_blocking(move || {
                player.command_async(&["sub-reload"], MPV_COMMAND_TIMEOUT)
            })
            .await
            .map_err(|_| DomainError::SubtitleUnavailable)?
            .map_err(|_| DomainError::SubtitleUnavailable)
        })
    }

    fn switch_variant<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        let key = key.clone();
        Box::pin(async move {
            let (old_player, old_fwd, old_ts) = self.live_player(&key)?;
            let resolved = self.resolver.resolve_stream(&start.account, &start.grant)?;
            let resolved_url = resolved.url;
            let stream_id = resolved.stream_id;
            let failure_lookup = self.resolver.failure_lookup();
            let wid = (self.wid_lookup)(&key.window_label.0).ok_or(DomainError::InvalidInput)?;
            let (api, allow_file, ao_null, sink, k2, obs, proxy_option) = (
                self.api.clone(),
                self.allow_file_in_debug,
                self.ao_null,
                self.event_sink.clone(),
                key.clone(),
                self.pause_observer(),
                mypikpak_core::sync::read(&self.proxy_option).0.clone(),
            );
            let start_paused = start.paused;
            let cand_stream_id = stream_id.clone();
            let (cand, cand_fwd, cand_ts, mut new_subs, _) =
                mypikpak_core::tasks::spawn_blocking(move || {
                    switch_candidate_sync(
                        api,
                        allow_file,
                        ao_null,
                        sink,
                        &k2,
                        wid,
                        &start,
                        &resolved_url,
                        cand_stream_id,
                        failure_lookup,
                        &old_player,
                        &old_fwd,
                        &old_ts,
                        obs,
                        &proxy_option,
                    )
                })
                .await
                .map_err(|_| DomainError::NetworkFailed)??;

            let swap_res: Result<Option<Arc<Player>>, DomainError> = {
                let mut guard = mypikpak_core::sync::lock(&self.sessions);
                match guard.get_mut(&(key.window_label.0.clone(), key.generation)) {
                    Some(slot) if !slot.released => {
                        slot.timer_handle = None;
                        slot.silence_active = true;
                        slot.forward_enabled = cand_fwd;
                        slot.track_state = cand_ts;
                        slot.stream_id = stream_id;
                        slot.merge_temp_subtitles(&mut new_subs);
                        Ok(slot.player.replace(cand.clone()))
                    }
                    _ => Err(DomainError::StaleSession),
                }
            };
            let prev = match swap_res {
                Ok(prev) => prev,
                Err(err) => {
                    Self::discard_player(cand, new_subs, Vec::new()).await;
                    return Err(err);
                }
            };
            if let Some(old) = prev {
                let _ = mypikpak_core::tasks::spawn_blocking(move || old.close()).await;
            }
            if start_paused && let Ok(rt) = tokio::runtime::Handle::try_current() {
                Self::sync_pause_slot(
                    &self.sessions,
                    &self.clock,
                    &self.active_timers,
                    &rt,
                    &key,
                    true,
                );
            }
            Ok(())
        })
    }

    fn release_once<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        let key = key.clone();
        Box::pin(async move {
            let (player, mut subs, mut retired) = {
                let mut guard = mypikpak_core::sync::lock(&self.sessions);
                let Some(mut slot) = guard.remove(&(key.window_label.0.clone(), key.generation))
                else {
                    return Ok(());
                };
                slot.timer_handle = None;
                slot.released = true;
                slot.forward_enabled.store(false, Ordering::SeqCst);
                slot.pending = None;
                (
                    slot.player.take(),
                    std::mem::take(&mut slot.temp_subtitles),
                    std::mem::take(&mut slot.retired_subtitles),
                )
            };
            {
                let mut rel = mypikpak_core::sync::lock(&self.released_keys);
                if rel.len() >= MPV_MAX_RELEASED_KEYS {
                    rel.pop_front();
                }
                rel.push_back((
                    key.playback_id.0.clone(),
                    key.window_label.0.clone(),
                    key.generation,
                ));
            }
            let (outcome, result) = if let Some(player) = player {
                match mypikpak_core::tasks::spawn_blocking(move || player.close()).await {
                    Ok(Ok(())) => ("ok", Ok(())),
                    Ok(Err(error)) => ("close_failed", Err(map_cmd_err(error))),
                    Err(_) => ("join_failed", Err(DomainError::NetworkFailed)),
                }
            } else {
                ("ok", Ok(()))
            };
            cleanup_temp_files(&mut subs);
            cleanup_retired_files(&mut retired);
            crate::platform::diag::PlaybackSwitchDiag.controller_release_outcome(outcome);
            result
        })
    }
}
