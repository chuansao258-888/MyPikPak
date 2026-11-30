pub use crate::playback_common::*;

use mypikpak_domain::playback::PlaybackPhase;
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackAction, PlaybackId, SessionKey, WindowLabel},
};
use std::sync::{Arc, atomic::Ordering};

#[tokio::test]
async fn open_answer_after_account_switch_does_not_commit() {
    let harness = Harness::new().await;
    let gate = Latch::new();
    harness.ports.gate_next_resolve(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let task = tokio::spawn(async move {
        service
            .open(&session_id, "viewer-a", EntryId("v1".into()))
            .await
    });
    with_timeout("resolve gate", gate.entered()).await;
    // The account switches while the resolve answer is still in flight.
    let new_session = harness.relogin("account-b").await;
    gate.finish();
    let result = with_timeout("open join", task).await.expect("join");
    assert_eq!(result, Err(DomainError::SessionChanged), "M8A-16 fence");
    // The late answer committed nothing: no slot, no controller call, no rows.
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 0);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 0);
    assert!(harness.store.rows_for("account-a").is_empty());
    let phantom = SessionKey {
        playback_id: PlaybackId("p-1".into()),
        window_label: WindowLabel("viewer-a".into()),
        generation: 1,
    };
    assert_eq!(
        with_timeout(
            "subscribe",
            harness.service.subscribe_events(&phantom, &new_session)
        )
        .await
        .map(|_| ()),
        Err(DomainError::StaleSession)
    );
}

#[tokio::test]
async fn step_answer_after_account_switch_does_not_commit() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let gate = Latch::new();
    harness.ports.gate_next_resolve(gate.clone());
    let service = Arc::clone(&harness.service);
    let session_id = harness.session_id.clone();
    let key = opened.key.clone();
    let task = tokio::spawn(async move {
        service
            .control(&key, &session_id, PlaybackAction::StepNext)
            .await
    });
    with_timeout("resolve gate", gate.entered()).await;
    harness.relogin("account-b").await;
    gate.finish();
    let result = with_timeout("step join", task).await.expect("join");
    assert_eq!(result, Err(DomainError::SessionChanged), "M8A-16 fence");
    // No release/start of a new generation happened for the dead account.
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 0);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 1);
    // Only the baseline row (M8-R27 open write) exists; the step committed nothing.
    let rows = harness.store.rows_for("account-a");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_id.0, "v1");
    assert_eq!(rows[0].position_ms, 0);
}

#[tokio::test]
async fn step_start_failure_keeps_the_old_generation_alive() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    // M8-R96 A: report the first restart so the old generation is controllable.
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    harness.ports.fail_next_start.store(true, Ordering::Relaxed);
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::StepNext).await,
        Err(DomainError::NetworkFailed)
    );
    // M8-R23: the new generation never started, so nothing was released and
    // the old generation stays fully alive.
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 0);
    let alive = harness
        .control(&opened.key, PlaybackAction::Pause)
        .await
        .expect("old generation still controllable");
    assert_eq!(alive.key, opened.key);
    assert_eq!(alive.film.index, 0);
    assert_eq!(alive.state.phase, PlaybackPhase::Paused);
    assert_eq!(harness.ports.pause.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn concurrent_opens_of_one_window_release_exactly_once() {
    // M8-R24: opens of one window serialize on a per-window lock. Without it,
    // an open that fails at controller.start can leave the displaced baseline
    // unreleased while its own never-started record gets released.
    for bad_first in [true, false] {
        let harness = Harness::new().await;
        let baseline = harness.open("viewer-a", "v1").await.expect("baseline");
        let gate = Latch::new();
        harness.ports.gate_next_start(gate.clone());
        if bad_first {
            // The next open of this window is the one that fails to start.
            harness.ports.fail_start_entry("p-2");
        } else {
            harness.ports.fail_resolve_entry("v2");
        }
        let service = Arc::clone(&harness.service);
        let session_id = harness.session_id.clone();
        let spawn_open = |entry: &'static str| {
            let service = Arc::clone(&service);
            let session_id = session_id.clone();
            tokio::spawn(async move {
                service
                    .open(&session_id, "viewer-a", EntryId(entry.into()))
                    .await
            })
        };
        let (bad_task, good_task) = if bad_first {
            (spawn_open("v2"), spawn_open("v3"))
        } else {
            let good = spawn_open("v3");
            let bad = spawn_open("v2");
            (bad, good)
        };
        if bad_first {
            with_timeout("start gate", gate.entered()).await;
        }
        gate.finish();
        let bad = with_timeout("bad join", bad_task).await.expect("join");
        let good = with_timeout("good join", good_task).await.expect("join");
        let good = good.expect("the clean open must succeed");
        assert!(bad.is_err(), "bad_first={bad_first}");
        // Exactly the baseline was released — no phantom, no leak.
        let released = harness.ports.released_keys.lock().unwrap().clone();
        assert_eq!(
            released,
            vec![baseline.key.clone()],
            "bad_first={bad_first}"
        );
        assert_eq!(
            harness.control(&baseline.key, PlaybackAction::Play).await,
            Err(DomainError::StaleSession)
        );
        let live = harness.control(&good.key, PlaybackAction::Play).await;
        // M8-R96 A: the fresh open reports Loading; after its first restart
        // the winner must be controllable.
        assert_eq!(
            live,
            Err(DomainError::InvalidInput),
            "winner waits for its first restart while Loading"
        );
        harness
            .send_event(restart_state(
                &good.key,
                PlaybackPhase::Playing,
                good.state.duration_ms,
            ))
            .await;
        let live = harness
            .control(&good.key, PlaybackAction::Play)
            .await
            .expect("winner stays controllable");
        assert_eq!(live.key, good.key);
        harness.close(&good.key).await.expect("close winner");
        let released = harness.ports.released_keys.lock().unwrap().clone();
        assert_eq!(
            released,
            vec![baseline.key.clone(), good.key.clone()],
            "bad_first={bad_first}: both controllers released exactly once"
        );
    }
}
