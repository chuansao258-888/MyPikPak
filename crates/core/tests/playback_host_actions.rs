#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, PlaybackAction, PlaybackEvent, PlaybackEventKind, PlaybackId, PlaybackPhase,
        SessionKey, ViewerHostAction, WindowLabel,
    },
};
use playback_common::*;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn host_action_with_capability_off_is_unsupported() {
    let harness = Harness::without_media_capability().await;
    let phantom = SessionKey {
        playback_id: PlaybackId("p-ghost".into()),
        window_label: WindowLabel("viewer-a".into()),
        generation: 1,
    };
    assert_eq!(
        harness
            .service
            .request_host_action(&phantom, "whatever", ViewerHostAction::Share)
            .await,
        Err(DomainError::UnsupportedCapability)
    );
    assert!(harness.ports.host_requests.lock().unwrap().is_empty());
    // The open itself is gated too: nothing can be reached without the capability.
    assert_eq!(
        harness.open("viewer-a", "v1").await,
        Err(DomainError::UnsupportedCapability)
    );
}

#[tokio::test]
async fn host_action_is_routed_to_the_sink_with_entry_and_session() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    harness
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect("step to v2");
    let live = SessionKey {
        generation: 2,
        ..opened.key.clone()
    };
    for action in [
        ViewerHostAction::Share,
        ViewerHostAction::MoveToTrash,
        ViewerHostAction::Rename,
    ] {
        harness
            .service
            .request_host_action(&live, &harness.session_id, action.clone())
            .await
            .expect("routed");
    }
    let seen = harness.ports.host_requests.lock().unwrap().clone();
    let actions: Vec<_> = seen.iter().map(|(a, _, _)| a.clone()).collect();
    assert_eq!(
        actions,
        vec![
            ViewerHostAction::Share,
            ViewerHostAction::MoveToTrash,
            ViewerHostAction::Rename
        ]
    );
    for (_, routed_entry, key) in &seen {
        assert_eq!(
            routed_entry,
            &EntryId("v2".into()),
            "current film item (M8A-18)"
        );
        assert_eq!(key, &live, "the sink receives the owning session");
    }
}

#[tokio::test]
async fn host_action_from_non_owner_is_stale() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let before = harness.ports.host_requests.lock().unwrap().len();
    for (label, bad) in [
        (
            "wrong generation",
            SessionKey {
                generation: 7,
                ..opened.key.clone()
            },
        ),
        (
            "wrong playback id",
            SessionKey {
                playback_id: PlaybackId("p-ghost".into()),
                ..opened.key.clone()
            },
        ),
        (
            "wrong window",
            SessionKey {
                window_label: WindowLabel("viewer-zzz".into()),
                ..opened.key.clone()
            },
        ),
    ] {
        assert_eq!(
            harness
                .service
                .request_host_action(&bad, &harness.session_id, ViewerHostAction::Star)
                .await,
            Err(DomainError::StaleSession),
            "{label}"
        );
    }
    assert_eq!(harness.ports.host_requests.lock().unwrap().len(), before);
}

#[tokio::test]
async fn keep_long_edge_is_routed_to_the_viewer() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    // M8-R96 A: the first restart lands before the subscription, so the
    // session reports `Playing` and the subscription below sees only the
    // KeepLongEdge events.
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    let before = harness.ports.host_requests.lock().unwrap().len();
    // M8-R26: the event must carry the value, for true and false alike.
    for keep in [true, false] {
        harness
            .service
            .request_host_action(
                &opened.key,
                &harness.session_id,
                ViewerHostAction::KeepLongEdge(keep),
            )
            .await
            .expect("keep long edge ok");
        let event = bounded_recv("viewer event", &mut events).await;
        assert_eq!(event.kind, PlaybackEventKind::KeepLongEdge { keep });
        let state = event.state.expect("state carried to the viewer");
        assert_eq!(state.phase, PlaybackPhase::Playing);
    }
    // M8A-18: it goes to the viewer as an event, never to the desktop sink.
    assert_eq!(harness.ports.host_requests.lock().unwrap().len(), before);
}

async fn bounded_recv(
    label: &'static str,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>,
) -> mypikpak_domain::playback::PlaybackEvent {
    with_timeout(label, rx.recv()).await.expect(label)
}

#[tokio::test]
async fn default_app_open_is_local_and_never_calls_the_remote() {
    let mut harness = Harness::new().await;
    let resolve_before = harness.ports.resolve.load(Ordering::Relaxed);
    let entry_before = harness.ports.entry_calls.load(Ordering::Relaxed);
    let sibling_before = harness.ports.sibling_calls.load(Ordering::Relaxed);
    harness
        .service
        .open_default_app(&harness.session_id, EntryId("v1".into()))
        .await
        .expect("local open");
    assert_eq!(harness.ports.opened.load(Ordering::Relaxed), 1);
    assert_eq!(
        harness.ports.resolve.load(Ordering::Relaxed),
        resolve_before
    );
    assert_eq!(
        harness.ports.entry_calls.load(Ordering::Relaxed),
        entry_before
    );
    assert_eq!(
        harness.ports.sibling_calls.load(Ordering::Relaxed),
        sibling_before
    );
    // The call is fenced: a dead login session never reaches the opener (M8A-18).
    let stale = harness.session_id.clone();
    harness.switch_account("account-b").await;
    assert_eq!(
        harness
            .service
            .open_default_app(&stale, EntryId("v1".into()))
            .await,
        Err(DomainError::SessionChanged)
    );
    assert_eq!(harness.ports.opened.load(Ordering::Relaxed), 1);
    assert_eq!(
        harness
            .service
            .open_default_app(&harness.session_id, EntryId("".into()))
            .await,
        Err(DomainError::InvalidInput)
    );
}

#[tokio::test]
async fn concurrent_controls_on_one_session_are_serialized() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    // M8-R96 A: deliver the first restart so controls are not phase-blocked.
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    let gate = Latch::new();
    harness.ports.gate_next_play(gate.clone());
    let service = harness.service.clone();
    let session_id = harness.session_id.clone();
    let first_key = opened.key.clone();
    let task_one = {
        let service = service.clone();
        let session_id = session_id.clone();
        let key = first_key.clone();
        tokio::spawn(async move {
            service
                .control(&key, &session_id, PlaybackAction::Play)
                .await
        })
    };
    with_timeout("gate entered", gate.entered()).await;
    let task_two = {
        let service = service.clone();
        let session_id = session_id.clone();
        let key = first_key.clone();
        tokio::spawn(async move {
            service
                .control(&key, &session_id, PlaybackAction::Pause)
                .await
        })
    };
    // While the first controller call is in flight, the second must not run:
    // the pause counter stays zero (M8-R19 session command serialization).
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        harness.ports.pause.load(Ordering::Relaxed),
        0,
        "second control must wait for the first to leave the controller"
    );
    gate.finish();
    let second = with_timeout("second control", task_two)
        .await
        .expect("join")
        .expect("second control ok");
    assert_eq!(
        second.state.phase,
        PlaybackPhase::Paused,
        "it ran after the first"
    );
    let first = with_timeout("first control", task_one)
        .await
        .expect("join one");
    assert!(first.is_ok());
    assert_eq!(harness.ports.play.load(Ordering::Relaxed), 1);
    assert_eq!(harness.ports.pause.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn no_lock_is_held_across_remote_calls() {
    let harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v1").await.expect("open b");
    // M8-R96 A: B's first restart makes window B free to control.
    harness
        .send_event(restart_state(
            &b.key,
            PlaybackPhase::Playing,
            b.state.duration_ms,
        ))
        .await;
    let gate = Latch::new();
    harness.ports.gate_next_resolve(gate.clone());
    let service = harness.service.clone();
    let session_id = harness.session_id.clone();
    let stepping = {
        let service = service.clone();
        let session_id = session_id.clone();
        let key = a.key.clone();
        tokio::spawn(async move {
            service
                .control(&key, &session_id, PlaybackAction::StepNext)
                .await
        })
    };
    with_timeout("resolve gate entered", gate.entered()).await;
    // A's parked remote call must not block window B (per-session locks only).
    let toggled = harness
        .control(&b.key, PlaybackAction::Toggle)
        .await
        .expect("B free");
    assert_eq!(toggled.state.phase, PlaybackPhase::Paused);
    gate.finish();
    let stepped = with_timeout("step finished", stepping)
        .await
        .expect("join")
        .expect("step ok");
    assert_eq!(stepped.key.generation, a.key.generation + 1);
    assert_eq!(
        stepped.film.items[stepped.film.index as usize].entry_id.0,
        "v2"
    );
}

#[tokio::test]
async fn late_event_after_close_window_is_dropped() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    with_timeout("close_window", harness.service.close_window("viewer-a")).await;
    let ghost = PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::PositionTick,
        state: None,
        position_ms: Some(30_000),
        tracks: None,
        film: None,
    };
    harness.send_event(ghost).await;
    assert!(events.try_recv().is_err());
    assert_eq!(harness.service.stale_event_count(), 1);
}
