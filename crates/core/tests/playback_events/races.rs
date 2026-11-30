pub use crate::playback_common::*;

use mypikpak_domain::{
    error::DomainError,
    playback::{
        PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackId, PlaybackPhase,
        PlaybackState, SessionKey, WindowLabel,
    },
};
use std::sync::{Arc, atomic::Ordering};

pub fn bump(key: &SessionKey, generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(key.playback_id.0.clone()),
        window_label: WindowLabel(key.window_label.0.clone()),
        generation,
    }
}
#[tokio::test]
async fn close_window_during_step_releases_the_new_generation() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let key = opened.key.clone();
    let stepping = tokio::spawn(async move {
        service
            .control(
                &key,
                &session_id,
                mypikpak_domain::playback::PlaybackAction::StepNext,
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    // Spawn the close and wait until its claim is observable; the controller
    // release itself serializes behind the parked start (M8-R24).
    let closer = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.close_window("viewer-a").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        !harness.service.has_window("viewer-a"),
        "close claimed the window"
    );
    gate.finish();
    with_timeout("closer join", closer).await.expect("join");
    let result = with_timeout("step join", stepping).await.expect("join");
    assert_eq!(result, Err(DomainError::StaleSession), "M8-R24");
    // start == release: the step released its parked new generation and the
    // closer released the old one; no window slot remains.
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 2);
    let mut released = harness.ports.released_keys.lock().unwrap().clone();
    released.sort_by_key(|key| key.generation);
    assert_eq!(released, vec![opened.key.clone(), bump(&opened.key, 2)]);
    assert_eq!(
        harness
            .control(
                &bump(&opened.key, 2),
                mypikpak_domain::playback::PlaybackAction::Play
            )
            .await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(
        harness.subscribe(&bump(&opened.key, 2)).await.map(|_| ()),
        Err(DomainError::StaleSession)
    );
}

#[tokio::test]
async fn close_account_during_open_releases_and_fails() {
    let harness = Harness::new().await;
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let opening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v1".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    let closer = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.close_account("account-a").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        !harness.service.has_window("viewer-a"),
        "close claimed the window"
    );
    gate.finish();
    with_timeout("closer join", closer).await.expect("join");
    let result = with_timeout("open join", opening).await.expect("join");
    assert_eq!(result, Err(DomainError::StaleSession), "M8-R24");
    // The starter released the controller it started; nothing dangles.
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 1);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    // The window holds no slot: a fresh open starts at generation one and the
    // aborted attempt left no history row behind.
    let phantom = SessionKey {
        playback_id: PlaybackId("p-1".into()),
        window_label: WindowLabel("viewer-a".into()),
        generation: 1,
    };
    assert_eq!(
        harness.subscribe(&phantom).await.map(|_| ()),
        Err(DomainError::StaleSession)
    );
    let new_open = harness
        .open("viewer-a", "v1")
        .await
        .expect("open after close");
    assert_eq!(new_open.key.generation, 1, "the closed window starts fresh");
    // The aborted attempt wrote no row; only the fresh open's M8-R27 row exists.
    let rows = harness.store.rows_for("account-a");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_id.0, "v1");
}

#[tokio::test]
async fn close_during_reconnect_releases_the_new_generation() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let gate = Latch::new();
    // Park inside the refresh await, before any new-generation start.
    harness.ports.gate_next_refresh(gate.clone());
    let service = Arc::clone(&harness.service);
    let event = link_expired(&opened.key, 20_000);
    let reconnecting = tokio::spawn(async move { service.on_media_event(event).await });
    with_timeout("refresh gate", gate.entered()).await;
    let closer = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.close_account("account-a").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        !harness.service.has_window("viewer-a"),
        "close claimed the window"
    );
    gate.finish();
    with_timeout("closer join", closer).await.expect("join");
    with_timeout("reconnect join", reconnecting)
        .await
        .expect("join");
    // start == release and no window slot left (M8-R24).
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 2);
    assert_eq!(
        harness
            .control(
                &bump(&opened.key, 2),
                mypikpak_domain::playback::PlaybackAction::Play
            )
            .await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(
        harness
            .control(&opened.key, mypikpak_domain::playback::PlaybackAction::Play)
            .await,
        Err(DomainError::StaleSession)
    );
}

#[tokio::test]
async fn open_start_answer_after_account_switch_is_rolled_back() {
    let mut harness = Harness::new().await;
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let opening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v1".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    // The login session changes while controller.start is in flight.
    let new_session = harness.relogin("account-b").await;
    harness.session_id = new_session;
    gate.finish();
    let result = with_timeout("open join", opening).await.expect("join");
    assert_eq!(result, Err(DomainError::SessionChanged), "M8A-33");
    // The started controller was released again; the window holds no slot.
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 1);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    let phantom = SessionKey {
        playback_id: PlaybackId("p-none".into()),
        window_label: WindowLabel("viewer-a".into()),
        generation: 1,
    };
    assert_eq!(
        harness
            .control(&phantom, mypikpak_domain::playback::PlaybackAction::Play)
            .await,
        Err(DomainError::StaleSession)
    );
    assert!(harness.store.rows_for("account-a").is_empty());
}

fn link_expired(key: &SessionKey, position_ms: u64) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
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
async fn close_account_during_reopen_releases_both_sessions() {
    // M8A-43: while a reopen is parked in controller.start the displaced slot
    // is invisible to close paths; on the abort the displaced session must be
    // claimed and released, never restored as a zombie of the closed account.
    let harness = Harness::new().await;
    let baseline = harness.open("viewer-a", "v1").await.expect("baseline");
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let reopening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v2".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    let closer = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.close_account("account-a").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(!harness.service.has_window("viewer-a"));
    gate.finish();
    with_timeout("closer join", closer).await.expect("join");
    let result = with_timeout("reopen join", reopening).await.expect("join");
    assert_eq!(result, Err(DomainError::StaleSession), "M8A-43");
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 2);
    let mut released = harness.ports.released_keys.lock().unwrap().clone();
    released.sort_by_key(|k| k.playback_id.0.clone());
    assert_eq!(
        released
            .iter()
            .map(|k| k.playback_id.0.clone())
            .collect::<Vec<_>>(),
        vec![baseline.key.playback_id.0.clone(), "p-2".to_owned()],
        "baseline and the aborted reopen each released exactly once"
    );
    assert_eq!(
        harness
            .control(
                &baseline.key,
                mypikpak_domain::playback::PlaybackAction::Play
            )
            .await,
        Err(DomainError::StaleSession),
        "no zombie session of the old account"
    );
}

#[tokio::test]
async fn close_window_during_reopen_releases_both_sessions() {
    let harness = Harness::new().await;
    let baseline = harness.open("viewer-a", "v1").await.expect("baseline");
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let reopening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v2".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    let closer = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.close_window("viewer-a").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(!harness.service.has_window("viewer-a"));
    gate.finish();
    with_timeout("closer join", closer).await.expect("join");
    let result = with_timeout("reopen join", reopening).await.expect("join");
    assert_eq!(result, Err(DomainError::StaleSession), "M8A-43");
    let released = harness.ports.released_keys.lock().unwrap().clone();
    assert_eq!(released.len(), 2);
    assert!(
        released
            .iter()
            .any(|k| k.playback_id == baseline.key.playback_id),
        "the displaced baseline was released"
    );
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn start_failure_after_account_switch_releases_the_displaced_session() {
    let mut harness = Harness::new().await;
    let baseline = harness.open("viewer-a", "v1").await.expect("baseline");
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    harness.ports.fail_next_start.store(true, Ordering::Relaxed);
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let reopening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v2".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    harness.session_id = harness.relogin("account-b").await;
    gate.finish();
    let result = with_timeout("reopen join", reopening).await.expect("join");
    assert_eq!(result, Err(DomainError::NetworkFailed));
    // The start failure came after a login change: the displaced session is
    // released instead of restored into the dead account's window (M8A-43).
    let released = harness.ports.released_keys.lock().unwrap().clone();
    assert_eq!(released, vec![baseline.key.clone()]);
    assert!(!harness.service.has_window("viewer-a"));
    assert_eq!(
        harness
            .control(
                &baseline.key,
                mypikpak_domain::playback::PlaybackAction::Play
            )
            .await,
        Err(DomainError::StaleSession)
    );
}

#[tokio::test]
async fn start_failure_restores_the_displaced_session() {
    let harness = Harness::new().await;
    let baseline = harness.open("viewer-a", "v1").await.expect("baseline");
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    harness.ports.fail_next_start.store(true, Ordering::Relaxed);
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let reopening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v2".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    gate.finish();
    let result = with_timeout("reopen join", reopening).await.expect("join");
    assert_eq!(result, Err(DomainError::NetworkFailed));
    // A plain start failure restores the displaced session: still owned, not
    // released, controllable, and nothing was released (M8A-43, existing
    // behaviour kept).
    assert!(harness.ports.released_keys.lock().unwrap().is_empty());
    // M8-R96 A: the restored baseline gets its first restart, then is
    // controllable again.
    harness
        .send_event(restart_state(
            &baseline.key,
            PlaybackPhase::Playing,
            baseline.state.duration_ms,
        ))
        .await;
    let alive = harness
        .control(
            &baseline.key,
            mypikpak_domain::playback::PlaybackAction::Pause,
        )
        .await
        .expect("restored session is controllable");
    assert_eq!(alive.key, baseline.key);
    assert!(harness.service.has_window("viewer-a"));
}

#[tokio::test]
async fn open_gates_are_pruned_when_windows_close() {
    // M8A-45: the per-window open lock does not outlive its window.
    let harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v2").await.expect("open b");
    assert_eq!(harness.service.open_gate_count(), 2);
    harness.close(&a.key).await.expect("close a");
    assert_eq!(harness.service.open_gate_count(), 1);
    harness.close(&b.key).await.expect("close b");
    assert_eq!(harness.service.open_gate_count(), 0);

    // A window with a waiting opener keeps its gate until that opener leaves.
    let _held = harness.open("viewer-c", "v3").await.expect("open c");
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let reopening = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-c",
                mypikpak_domain::playback::EntryId("v1".into()),
            )
            .await
    });
    with_timeout("start gate", gate.entered()).await;
    let closer = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.close_window("viewer-c").await })
    };
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    // The parked opener still waits, so the gate survives the close...
    assert_eq!(harness.service.open_gate_count(), 1);
    gate.finish();
    let aborted = with_timeout("reopen join", reopening).await.expect("join");
    assert_eq!(aborted, Err(DomainError::StaleSession));
    with_timeout("closer join", closer).await.expect("join");
    // ...and is pruned once that opener returns.
    assert_eq!(harness.service.open_gate_count(), 0);
}
