#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use mypikpak_core::playback::STREAM_REFRESH_OPERATION;
use mypikpak_domain::{
    error::DomainError,
    playback::{
        MediaTrack, MediaVariant, PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase,
        PlaybackRate, PlaybackState, SessionKey, TrackKind, VariantLabel,
    },
};
use playback_common::{Harness, Latch, restart_state, tick, with_timeout};

fn failed_event(key: &SessionKey, failure: PlaybackFailure, position_ms: u64) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(failure),
            position_ms,
            duration_ms: 60_000,
            variant_id: Some("original".into()),
            ..Default::default()
        }),
        position_ms: Some(position_ms),
        tracks: None,
        film: None,
    }
}

#[tokio::test]
async fn playback_network_failed_reconnects_once_with_a_fresh_link_and_current_position() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::PositionTick,
        state: None,
        position_ms: Some(8_000),
        tracks: None,
        film: None,
    })
    .await;
    let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
    let start_before = h.ports.start.load(Ordering::Relaxed);

    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        8_000,
    ))
    .await;

    // PLN-1: a fresh link, current position, one automatic reconnect.
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before + 1);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    let started = h.ports.m8b.started_with.lock().unwrap();
    let (key2, start) = started.last().unwrap();
    assert_eq!(key2.generation, opened.key.generation + 1);
    assert_eq!(start.grant.expose(), "synthetic-refresh-2");
    assert_eq!(start.position_ms, 8_000);
    drop(started);
    assert_eq!(
        h.service
            .bootstrap("viewer-1")
            .unwrap()
            .opened
            .key
            .generation,
        opened.key.generation + 1
    );
}

#[tokio::test]
async fn playback_network_failed_second_failure_shows_card_and_manual_retry_reconnects() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut rx = h.subscribe(&opened.key).await.unwrap();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    while rx.try_recv().is_ok() {}

    // The automatic reconnect cannot start: the session lands on the
    // NetworkFailed failure card instead of looping.
    h.ports.fail_next_start.store(true, Ordering::Release);
    let start_before = h.ports.start.load(Ordering::Relaxed);
    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        5_000,
    ))
    .await;
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    assert_eq!(
        h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
        PlaybackPhase::Failed(PlaybackFailure::NetworkFailed)
    );
    let mut phases = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let Some(state) = event.state {
            phases.push(state.phase);
        }
    }
    assert_eq!(
        phases,
        vec![
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
            PlaybackPhase::Reconnecting,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
        ]
    );

    // A second NetworkFailed event does not trigger another automatic reconnect.
    let start_after_card = h.ports.start.load(Ordering::Relaxed);
    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        5_000,
    ))
    .await;
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_after_card);

    // Card retry = reconnect (PLN-1 fresh link).
    let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
    let reconnected = with_timeout(
        "reconnect_stream",
        h.service.reconnect_stream(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before + 1);
    assert_eq!(reconnected.key.generation, opened.key.generation + 1);
    assert_eq!(reconnected.state.phase, PlaybackPhase::Playing);
    let started = h.ports.m8b.started_with.lock().unwrap();
    assert_eq!(
        started.last().unwrap().1.grant.expose(),
        "synthetic-refresh-3"
    );
}

/// Lets the video fail at 8 s and run into the automatic reconnect; the new
/// generation then shows one frame out of the cache.
async fn reconnected_once(h: &Harness, failure: PlaybackFailure) -> SessionKey {
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(restart_state(&opened.key, PlaybackPhase::Playing, 60_000))
        .await;
    let start_before = h.ports.start.load(Ordering::Relaxed);
    h.send_event(failed_event(&opened.key, failure, 8_000))
        .await;
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    let key = h.service.bootstrap("viewer-1").unwrap().opened.key;
    h.send_event(restart_state(&key, PlaybackPhase::Playing, 60_000))
        .await;
    h.send_event(tick(&key, 8_100)).await;
    key
}

#[tokio::test]
async fn lc76_e_a_frame_from_the_cache_does_not_give_the_reconnect_back() {
    for failure in [PlaybackFailure::NetworkFailed, PlaybackFailure::LinkExpired] {
        let h = Harness::new().await;
        let key = reconnected_once(&h, failure).await;
        let start_before = h.ports.start.load(Ordering::Relaxed);
        let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
        h.send_event(failed_event(&key, failure, 8_100)).await;

        assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before);
        assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before);
        let shown = h.service.bootstrap("viewer-1").unwrap().opened;
        assert_eq!(shown.key, key);
        assert_eq!(shown.state.phase, PlaybackPhase::Failed(failure));
        assert_eq!(shown.state.position_ms, 8_100);
    }
}

#[tokio::test]
async fn lc76_e_playing_on_gives_the_reconnect_back() {
    for failure in [PlaybackFailure::NetworkFailed, PlaybackFailure::LinkExpired] {
        let h = Harness::new().await;
        let key = reconnected_once(&h, failure).await;
        let start_before = h.ports.start.load(Ordering::Relaxed);
        h.send_event(tick(&key, 13_000)).await;
        h.send_event(failed_event(&key, failure, 13_000)).await;
        assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    }
}

#[tokio::test]
async fn lc76_e_a_seek_does_not_give_the_reconnect_back() {
    let h = Harness::new().await;
    let key = reconnected_once(&h, PlaybackFailure::NetworkFailed).await;
    with_timeout("seek", h.service.seek(&key, &h.session_id, 40_000))
        .await
        .unwrap();
    h.send_event(tick(&key, 40_200)).await;
    let start_before = h.ports.start.load(Ordering::Relaxed);
    h.send_event(failed_event(&key, PlaybackFailure::NetworkFailed, 40_200))
        .await;
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before);
}

#[tokio::test]
async fn playback_stale_generation_network_failure_is_dropped() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        1_000,
    ))
    .await;
    let key2 = h.service.bootstrap("viewer-1").unwrap().opened.key;
    assert_eq!(key2.generation, opened.key.generation + 1);
    h.send_event(restart_state(&key2, PlaybackPhase::Playing, 60_000))
        .await;
    let start_before = h.ports.start.load(Ordering::Relaxed);

    let outcome = h.service.dispatch_media_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        1_000,
    ));
    assert!(outcome.is_none());
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before);
    assert_eq!(
        h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
        PlaybackPhase::Playing
    );
}

#[tokio::test]
async fn playback_reconnect_stream_rejects_non_network_failure_phases() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    assert_eq!(
        with_timeout(
            "reconnect while playing",
            h.service.reconnect_stream(&opened.key, &h.session_id),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
}

#[tokio::test]
async fn pln_1_network_failure_reconnects_once_with_a_fresh_link() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(vec![MediaVariant {
        variant_id: "720p".into(),
        label: VariantLabel::P720,
        selectable: true,
    }]);
    let opened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(opened.state.variant_id.as_deref(), Some("720p"));
    let old_grant = h
        .ports
        .m8b
        .started_with
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .1
        .grant
        .expose()
        .to_owned();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::PositionTick,
        state: None,
        position_ms: Some(8_000),
        tracks: None,
        film: None,
    })
    .await;
    with_timeout(
        "set rate",
        h.service
            .set_rate(&opened.key, &h.session_id, PlaybackRate::R1_5),
    )
    .await
    .unwrap();
    with_timeout(
        "set volume",
        h.service.set_volume(&opened.key, &h.session_id, 42, true),
    )
    .await
    .unwrap();
    let tracks = vec![MediaTrack {
        track_id: "a1".into(),
        kind: TrackKind::Audio,
        label: "English".into(),
        language: Some("en".into()),
        embedded: true,
        ff_index: Some(1),
        forced: false,
    }];
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::TracksChanged,
        state: None,
        position_ms: None,
        tracks: Some(tracks.clone()),
        film: None,
    })
    .await;
    with_timeout(
        "select audio",
        h.service.select_track(
            &opened.key,
            &h.session_id,
            TrackKind::Audio,
            Some("a1".into()),
        ),
    )
    .await
    .unwrap();
    let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
    let start_before = h.ports.start.load(Ordering::Relaxed);

    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        8_000,
    ))
    .await;

    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before + 1);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    let started = h.ports.m8b.started_with.lock().unwrap();
    let (key2, start) = started.last().unwrap();
    assert_eq!(key2.generation, opened.key.generation + 1);
    assert_ne!(start.grant.expose(), old_grant);
    assert_eq!(start.grant.expose(), "synthetic-refresh-2");
    assert_eq!(start.position_ms, 8_000);
    assert_eq!(start.variant_id, "720p");
    assert_eq!(start.rate, PlaybackRate::R1_5);
    assert_eq!(start.volume, 42);
    assert!(start.muted);
    assert_eq!(start.audio_track.as_deref(), Some("a1"));
    drop(started);
    assert_eq!(
        h.ports
            .refreshed_variants
            .lock()
            .unwrap()
            .last()
            .map(String::as_str),
        Some("720p")
    );
    let boot = h.service.bootstrap("viewer-1").unwrap().opened;
    assert_eq!(boot.state.position_ms, 8_000);
    assert_eq!(boot.state.variant_id.as_deref(), Some("720p"));
    assert_eq!(boot.state.rate, PlaybackRate::R1_5);
    assert_eq!(boot.state.volume, 42);
    assert!(boot.state.muted);
    assert_eq!(boot.state.tracks, tracks);
}

#[tokio::test]
async fn pln_1_falls_back_to_the_old_link_when_the_link_request_fails() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let old_grant = h
        .ports
        .m8b
        .started_with
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .1
        .grant
        .expose()
        .to_owned();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let mut rx = h.subscribe(&opened.key).await.unwrap();
    h.ports.fail_refresh.store(true, Ordering::Release);
    let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
    let start_before = h.ports.start.load(Ordering::Relaxed);

    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        7_000,
    ))
    .await;

    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before + 1);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    {
        let started = h.ports.m8b.started_with.lock().unwrap();
        let (key2, start) = started.last().unwrap();
        assert_eq!(key2.generation, opened.key.generation + 1);
        assert_eq!(start.grant.expose(), old_grant);
        assert_eq!(start.position_ms, 7_000);
    }
    let mut phases = Vec::new();
    for _ in 0..3 {
        phases.push(
            with_timeout("reconnect event", rx.recv())
                .await
                .unwrap()
                .state
                .unwrap()
                .phase,
        );
    }
    assert_eq!(
        phases,
        vec![
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed),
            PlaybackPhase::Reconnecting,
            PlaybackPhase::Playing,
        ]
    );
    assert!(rx.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn pln_1_falls_back_to_the_old_link_when_the_link_request_times_out() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let old_grant = h
        .ports
        .m8b
        .started_with
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .1
        .grant
        .expose()
        .to_owned();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.gate_next_refresh(gate.clone());
    let service = Arc::clone(&h.service);
    let event = failed_event(&opened.key, PlaybackFailure::NetworkFailed, 6_000);
    let reconnecting = tokio::spawn(async move { service.on_media_event(event).await });
    with_timeout("refresh gate", gate.entered()).await;
    assert_eq!(
        h.ports.start.load(Ordering::Relaxed),
        1,
        "no start before the link timeout"
    );
    tokio::time::advance(Duration::from_millis(8_000)).await;
    with_timeout("reconnect join", reconnecting)
        .await
        .expect("join");

    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 2);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 2);
    let started = h.ports.m8b.started_with.lock().unwrap();
    let (key2, start) = started.last().unwrap();
    assert_eq!(key2.generation, opened.key.generation + 1);
    assert_eq!(start.grant.expose(), old_grant);
    assert_eq!(start.position_ms, 6_000);
}

#[tokio::test]
async fn pln_1_retry_button_asks_for_a_fresh_link() {
    for entry in ["reconnect_stream", "refresh_stream"] {
        let h = Harness::new().await;
        let opened = h.open("viewer-1", "v1").await.unwrap();
        let initial_grant = h
            .ports
            .m8b
            .started_with
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .grant
            .expose()
            .to_owned();
        h.send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
        h.ports.fail_next_start.store(true, Ordering::Release);
        h.send_event(failed_event(
            &opened.key,
            PlaybackFailure::NetworkFailed,
            4_000,
        ))
        .await;
        assert_eq!(
            h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
            PlaybackPhase::Failed(PlaybackFailure::NetworkFailed)
        );
        let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
        let refreshed = if entry == "reconnect_stream" {
            with_timeout(
                entry,
                h.service.reconnect_stream(&opened.key, &h.session_id),
            )
            .await
        } else {
            with_timeout(entry, h.service.refresh_stream(&opened.key, &h.session_id)).await
        }
        .unwrap();
        assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before + 1);
        assert_eq!(refreshed.key.generation, opened.key.generation + 1);
        assert_eq!(refreshed.state.phase, PlaybackPhase::Playing);
        let started = h.ports.m8b.started_with.lock().unwrap();
        let grant = started.last().unwrap().1.grant.expose().to_owned();
        assert_ne!(grant, initial_grant);
        assert_eq!(grant, format!("synthetic-refresh-{}", refresh_before + 1));
    }
}

#[tokio::test]
async fn pln_1_closed_session_does_not_start_after_the_link_request() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.gate_next_refresh(gate.clone());
    let service = Arc::clone(&h.service);
    let event = failed_event(&opened.key, PlaybackFailure::NetworkFailed, 5_000);
    let reconnecting = tokio::spawn(async move { service.on_media_event(event).await });
    with_timeout("refresh gate", gate.entered()).await;
    let closer = {
        let service = Arc::clone(&h.service);
        tokio::spawn(async move { service.close_window("viewer-1").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        !h.service.has_window("viewer-1"),
        "close claimed the window"
    );
    gate.finish();
    with_timeout("closer join", closer).await.expect("join");
    with_timeout("reconnect join", reconnecting)
        .await
        .expect("join");
    assert_eq!(
        h.ports.start.load(Ordering::Relaxed),
        1,
        "a closed session must not start a player"
    );
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn pln_1_skips_the_link_request_when_refresh_is_disabled() {
    let h = Harness::omitting(&[STREAM_REFRESH_OPERATION]).await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let old_grant = h
        .ports
        .m8b
        .started_with
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .1
        .grant
        .expose()
        .to_owned();
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        4_000,
    ))
    .await;
    assert_eq!(
        h.ports.refresh.load(Ordering::Relaxed),
        refresh_before,
        "the link request is skipped without media.stream.refresh"
    );
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 2);
    let started = h.ports.m8b.started_with.lock().unwrap();
    assert_eq!(started.last().unwrap().1.grant.expose(), old_grant);
}

#[tokio::test]
async fn pln_2_reopen_after_network_failure_resolves_again() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(h.ports.resolve.load(Ordering::Relaxed), 1);
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    h.ports.fail_next_start.store(true, Ordering::Release);
    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        3_000,
    ))
    .await;
    assert_eq!(
        h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
        PlaybackPhase::Failed(PlaybackFailure::NetworkFailed)
    );
    let refresh_after_card = h.ports.refresh.load(Ordering::Relaxed);
    let start_after_card = h.ports.start.load(Ordering::Relaxed);

    h.send_event(failed_event(
        &opened.key,
        PlaybackFailure::NetworkFailed,
        3_000,
    ))
    .await;
    assert_eq!(
        h.ports.refresh.load(Ordering::Relaxed),
        refresh_after_card,
        "a spent automatic reconnect does not loop"
    );
    assert_eq!(
        h.ports.start.load(Ordering::Relaxed),
        start_after_card,
        "a spent automatic reconnect does not start again"
    );

    h.close(&opened.key).await.unwrap();
    let reopened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(
        h.ports.resolve.load(Ordering::Relaxed),
        2,
        "the second open resolves over the network instead of the cached descriptor"
    );
    assert_eq!(reopened.key.generation, 1);
}
