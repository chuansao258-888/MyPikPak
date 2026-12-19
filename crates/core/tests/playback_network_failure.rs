#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use std::sync::atomic::Ordering;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, PlaybackState, SessionKey,
    },
};
use playback_common::{Harness, restart_state, with_timeout};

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
async fn playback_network_failed_reconnects_once_with_same_grant_and_current_position() {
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

    // Same grant, current position, one automatic reconnect; no provider refresh.
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), start_before + 1);
    let started = h.ports.m8b.started_with.lock().unwrap();
    let (key2, start) = started.last().unwrap();
    assert_eq!(key2.generation, opened.key.generation + 1);
    assert_eq!(start.grant.expose(), "synthetic-refresh");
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

    // The automatic same-grant reconnect cannot start: the session lands on
    // the NetworkFailed failure card instead of looping.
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

    // Card retry = reconnect (same grant), not a provider refresh.
    let refresh_before = h.ports.refresh.load(Ordering::Relaxed);
    let reconnected = with_timeout(
        "reconnect_stream",
        h.service.reconnect_stream(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), refresh_before);
    assert_eq!(reconnected.key.generation, opened.key.generation + 1);
    assert_eq!(reconnected.state.phase, PlaybackPhase::Playing);
    let started = h.ports.m8b.started_with.lock().unwrap();
    assert_eq!(
        started.last().unwrap().1.grant.expose(),
        "synthetic-refresh"
    );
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
