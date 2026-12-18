#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! M8-R98b-4: no step of `playback_open` may outlive `PLAYBACK_OPEN_TIMEOUT`.
//! Both tests park a step that runs after the resolve (or behind the open
//! gate of a stalled open) and assert the call is reported as a timeout
//! within the shared 15 s deadline, under paused tokio time.

mod playback_common;

use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::EntryId;
use playback_common::*;
use std::sync::atomic::Ordering;

#[tokio::test(start_paused = true)]
async fn playback_open_times_out_when_a_step_after_resolve_blocks() {
    // M8-R98b-4: the remote resolve has returned; the very next step the open
    // performs — the entry read — blocks indefinitely. The open must still be
    // reported as failed within PLAYBACK_OPEN_TIMEOUT, not hang.
    let harness = Harness::new().await;
    let gate = Latch::new();
    harness.ports.gate_next_entry(gate.clone());
    let service = harness.service.clone();
    let session_id = harness.session_id.clone();

    let timed_out = tokio::spawn(async move {
        service
            .open(&session_id, "viewer-a", EntryId("v1".into()))
            .await
    });
    gate.entered().await;
    tokio::time::advance(std::time::Duration::from_secs(15)).await;

    let result = tokio::time::timeout(std::time::Duration::from_secs(60), timed_out)
        .await
        .expect("the open must end within the shared 15 s deadline")
        .expect("open task");
    assert_eq!(result, Err(DomainError::PlaybackOpenTimeout));
    // Nothing was committed and the gate was never entered.
    assert!(!harness.service.has_window("viewer-a"));
    assert_eq!(harness.service.open_gate_count(), 0);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn playback_open_times_out_when_the_window_gate_is_blocked() {
    // M8-R98b-4: the live 111 s hang shape — a second open of the same window
    // waits on the first (stalled) open. Waiting for the open gate is a step
    // after resolve and must share the 15 s deadline, not queue forever.
    let harness = Harness::new().await;
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = harness.service.clone();
    let session_id = harness.session_id.clone();

    let first = tokio::spawn(async move {
        service
            .open(&session_id, "viewer-a", EntryId("v1".into()))
            .await
    });
    gate.entered().await;
    let second_service = harness.service.clone();
    let second_session = harness.session_id.clone();
    let second = tokio::spawn(async move {
        second_service
            .open(&second_session, "viewer-a", EntryId("v2".into()))
            .await
    });
    // Let the second open reach the blocked per-window gate.
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(std::time::Duration::from_secs(15)).await;

    let first = tokio::time::timeout(std::time::Duration::from_secs(60), first)
        .await
        .expect("the blocked open ends at its own deadline")
        .expect("first open task");
    let second = tokio::time::timeout(std::time::Duration::from_secs(60), second)
        .await
        .expect("the gated second open ends within its own 15 s, not behind the first")
        .expect("second open task");
    assert_eq!(first, Err(DomainError::PlaybackOpenTimeout));
    assert_eq!(second, Err(DomainError::PlaybackOpenTimeout));
    assert!(!harness.service.has_window("viewer-a"));
    assert_eq!(harness.service.open_gate_count(), 0);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 1);
}
