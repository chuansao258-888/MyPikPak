#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{sync::Arc, time::Duration};

use mypikpak_core::drive::ForegroundActivityGate;

#[tokio::test(start_paused = true)]
async fn perf_r9_foreground_gate_yields_until_release_and_caps_at_timeout() {
    let gate = Arc::new(ForegroundActivityGate::default());
    gate.yield_if_busy(Duration::from_millis(250)).await;
    let guard = gate.enter();
    let waiting = tokio::spawn({
        let gate = gate.clone();
        async move { gate.yield_if_busy(Duration::from_millis(250)).await }
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    drop(guard);
    waiting.await.unwrap();
    let _guard = gate.enter();
    let started = tokio::time::Instant::now();
    gate.yield_if_busy(Duration::from_millis(250)).await;
    assert_eq!(started.elapsed(), Duration::from_millis(250));
}

mod playback_common;

use mypikpak_domain::playback::{
    PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, PlaybackState,
};
use playback_common::{Harness, with_timeout};
use std::sync::atomic::Ordering;

#[tokio::test(start_paused = true)]
async fn perf_r9_playback_descriptor_cache_hits_within_ttl_and_expires_after() {
    let h = Harness::new().await;
    h.open("viewer", "v1").await.unwrap();
    h.open("viewer", "v1").await.unwrap();
    assert_eq!(h.ports.resolve.load(Ordering::Relaxed), 1);
    tokio::time::advance(Duration::from_secs(61)).await;
    h.open("viewer", "v1").await.unwrap();
    assert_eq!(h.ports.resolve.load(Ordering::Relaxed), 2);
}

#[tokio::test(start_paused = true)]
async fn perf_r9_playback_descriptor_cache_invalidates_on_account_switch_and_refresh() {
    let mut h = Harness::new().await;
    let opened = h.open("viewer", "v1").await.unwrap();
    h.ports.fail_refresh.store(true, Ordering::Release);
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
            ..Default::default()
        }),
        position_ms: None,
        tracks: None,
        film: None,
    })
    .await;
    h.ports.fail_refresh.store(false, Ordering::Release);
    with_timeout(
        "refresh",
        h.service.refresh_stream(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    h.open("viewer", "v1").await.unwrap();
    assert_eq!(h.ports.resolve.load(Ordering::Relaxed), 2);
    h.service.retain_login_session(None).await;
    h.switch_account("account-b").await;
    h.open("viewer", "v1").await.unwrap();
    assert_eq!(h.ports.resolve.load(Ordering::Relaxed), 3);
    h.service.retain_login_session(None).await;
    h.switch_account("account-a").await;
    h.open("viewer", "v1").await.unwrap();
    assert_eq!(h.ports.resolve.load(Ordering::Relaxed), 4);
}
