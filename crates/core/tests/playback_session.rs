#[path = "playback_session/fences.rs"]
mod fences;
#[path = "playback_session/first_restart.rs"]
mod first_restart;
mod playback_common;
#[path = "playback_session/select.rs"]
mod select;

use mypikpak_core::playback::PlayHistoryStore;
use mypikpak_domain::{
    error::DomainError,
    playback::{
        HistoryClearScope, MediaCategory, PlaybackAction, PlaybackId, PlaybackPhase,
        ProgressReason, SessionKey, ViewerHostAction, WindowLabel,
    },
};
use playback_common::*;
use std::sync::atomic::Ordering;

fn replay_key(_base: &SessionKey, playback: &str, window: &str, generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(playback.into()),
        window_label: WindowLabel(window.into()),
        generation,
    }
}

fn counters(ports: &TestPorts) -> (usize, usize, usize, usize, usize, usize) {
    (
        ports.play.load(Ordering::Relaxed),
        ports.pause.load(Ordering::Relaxed),
        ports.start.load(Ordering::Relaxed),
        ports.release.load(Ordering::Relaxed),
        ports.resolve.load(Ordering::Relaxed),
        ports.opened.load(Ordering::Relaxed),
    )
}

#[tokio::test]
async fn open_registers_generation_one_and_captures_history_epoch() {
    let harness = Harness::new().await;
    // Raise the account epoch before the open so a captured 0 would be visible.
    for _ in 0..2 {
        harness
            .store
            .clear("account-a", &HistoryClearScope::All)
            .expect("epoch bump");
    }
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    assert_eq!(opened.key.generation, 1);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 1);
    // History writes carry the epoch captured at open, not a stale default.
    harness
        .history
        .record_progress(
            &opened.key,
            &entry("v1", MediaCategory::Video, Some("root")),
            5_000,
            60_000,
            ProgressReason::Pause,
        )
        .expect("record");
    let rows = harness.store.rows.lock().unwrap();
    assert_eq!(rows[0].2, 2, "session epoch captured at open");
}

#[tokio::test]
async fn open_with_capability_off_is_unsupported_and_creates_nothing() {
    let harness = Harness::without_media_capability().await;
    assert_eq!(
        harness.open("viewer-a", "v1").await,
        Err(DomainError::UnsupportedCapability)
    );
    assert_eq!(counters(&harness.ports), (0, 0, 0, 0, 0, 0));
    assert_eq!(harness.ports.entry_calls.load(Ordering::Relaxed), 0);
    // No session exists to control or close.
    let phantom = SessionKey {
        playback_id: PlaybackId("p-1".into()),
        window_label: WindowLabel("viewer-a".into()),
        generation: 1,
    };
    assert_eq!(
        harness.control(&phantom, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
    assert!(harness.store.rows.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn open_timeout_releases_the_gate_and_rolls_back_the_half_open_session() {
    let harness = Harness::new().await;
    let gate = Latch::new();
    harness.ports.gate_next_start(gate.clone());
    let service = harness.service.clone();
    let session_id = harness.session_id.clone();

    let timed_out = tokio::spawn(async move {
        service
            .open(
                &session_id,
                "viewer-a",
                mypikpak_domain::playback::EntryId("v1".into()),
            )
            .await
    });
    gate.entered().await;
    tokio::time::advance(std::time::Duration::from_secs(15)).await;

    assert_eq!(
        timed_out.await.expect("open task"),
        Err(DomainError::PlaybackOpenTimeout)
    );
    assert!(!harness.service.has_window("viewer-a"));
    assert_eq!(harness.service.open_gate_count(), 0);

    let reopened = harness
        .service
        .open(
            &harness.session_id,
            "viewer-a",
            mypikpak_domain::playback::EntryId("v1".into()),
        )
        .await
        .expect("next open must not wait on the timed-out gate");
    assert_eq!(reopened.key.window_label.0, "viewer-a");
}

#[tokio::test]
async fn open_of_missing_entry_is_media_unavailable_and_marks_history_unavailable() {
    let harness = Harness::new().await;
    harness.store.seed("account-a", resumable_row("v1", 5_000));
    harness
        .ports
        .fail_next_resolve
        .store(true, Ordering::Relaxed);
    assert_eq!(
        harness.open("viewer-a", "v1").await,
        Err(DomainError::DriveNotFound)
    );
    // M8-R15: the failed open marks the history row unavailable.
    assert_eq!(
        harness.store.row("account-a", "v1").unwrap().status,
        mypikpak_domain::playback::HistoryStatus::Unavailable
    );
    // Nothing was created or released.
    assert_eq!(counters(&harness.ports), (0, 0, 0, 0, 1, 0));
}

#[tokio::test]
async fn open_returns_resume_position_only_for_resumable_video_or_audio() {
    let harness = Harness::new().await;
    harness.store.seed("account-a", resumable_row("p1", 5_000));
    harness.store.seed("account-a", resumable_row("a1", 7_000));
    let picture = harness.open("viewer-a", "p1").await.expect("open image");
    assert_eq!(picture.resume_from_ms, None);
    assert_eq!(picture.state.position_ms, 0);
    let audio = harness.open("viewer-b", "a1").await.expect("open audio");
    assert_eq!(audio.resume_from_ms, Some(7_000));
    assert_eq!(audio.state.position_ms, 7_000);
}

#[tokio::test]
async fn successful_open_restores_resumable() {
    let harness = Harness::new().await;
    harness.store.seed(
        "account-a",
        mypikpak_domain::playback::HistoryEntry {
            entry_id: mypikpak_domain::playback::EntryId("v1".into()),
            entry_name: "name-v1".into(),
            category: mypikpak_domain::playback::MediaCategory::Video,
            position_ms: 5_000,
            duration_ms: 60_000,
            status: mypikpak_domain::playback::HistoryStatus::Unavailable,
            updated_at: 1,
        },
    );
    harness.open("viewer-a", "v1").await.expect("open");
    assert_eq!(
        harness.store.row("account-a", "v1").unwrap().status,
        mypikpak_domain::playback::HistoryStatus::Resumable,
        "M8-R15: a successful open restores the resumable row"
    );
}

#[tokio::test]
async fn control_with_wrong_playback_id_is_stale_and_side_effect_free() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let bad = replay_key(&opened.key, "p-other", "viewer-a", 1);
    let before = counters(&harness.ports);
    assert_eq!(
        harness.control(&bad, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(counters(&harness.ports), before);
}

#[tokio::test]
async fn control_with_wrong_window_is_stale_and_side_effect_free() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let bad = replay_key(&opened.key, &opened.key.playback_id.0, "viewer-zzz", 1);
    let before = counters(&harness.ports);
    assert_eq!(
        harness.control(&bad, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(counters(&harness.ports), before);
}

#[tokio::test]
async fn control_with_wrong_generation_is_stale_and_side_effect_free() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let bad = replay_key(&opened.key, &opened.key.playback_id.0, "viewer-a", 9);
    let before = counters(&harness.ports);
    assert_eq!(
        harness.control(&bad, PlaybackAction::Pause).await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(counters(&harness.ports), before);
}

#[tokio::test]
async fn every_public_method_checks_the_triple() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let good = opened.key.clone();
    let table: Vec<(&'static str, SessionKey)> = vec![
        (
            "wrong playback id",
            replay_key(&good, "ghost", &good.window_label.0, good.generation),
        ),
        (
            "wrong window",
            replay_key(&good, &good.playback_id.0, "ghost-window", good.generation),
        ),
        (
            "wrong generation",
            replay_key(
                &good,
                &good.playback_id.0,
                &good.window_label.0,
                good.generation + 1,
            ),
        ),
    ];
    let before = counters(&harness.ports);
    for (label, bad) in table {
        assert_eq!(
            harness.control(&bad, PlaybackAction::Play).await,
            Err(DomainError::StaleSession),
            "{label} via control"
        );
        assert_eq!(
            harness.close(&bad).await,
            Err(DomainError::StaleSession),
            "{label} via close"
        );
        assert_eq!(
            harness
                .service
                .request_host_action(&bad, &harness.session_id, ViewerHostAction::Star)
                .await,
            Err(DomainError::StaleSession),
            "{label} via host action"
        );
        assert_eq!(
            harness.subscribe(&bad).await.map(|_| ()),
            Err(DomainError::StaleSession),
            "{label} via subscribe"
        );
    }
    assert_eq!(counters(&harness.ports), before);
    assert!(harness.ports.host_requests.lock().unwrap().is_empty());
    // M8-R96 A/R98b F1: the fresh session reports `Loading` until its first
    // restart; deliver that restart, then the real key must be controllable.
    harness
        .send_event(restart_state(
            &good,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    // The real key still works after all stale probes.
    assert!(harness.control(&good, PlaybackAction::Play).await.is_ok());
}

#[tokio::test]
async fn play_pause_toggle_transitions() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    // M8-R96 A: open reports Loading; the first restart drives Playing.
    assert_eq!(opened.state.phase, PlaybackPhase::Loading);
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    let paused = harness
        .control(&opened.key, PlaybackAction::Pause)
        .await
        .expect("pause");
    assert_eq!(paused.state.phase, PlaybackPhase::Paused);
    let played = harness
        .control(&opened.key, PlaybackAction::Play)
        .await
        .expect("play");
    assert_eq!(played.state.phase, PlaybackPhase::Playing);
    // M8A-15: toggle must call the controller in the matching direction.
    let toggled = harness
        .control(&opened.key, PlaybackAction::Toggle)
        .await
        .expect("toggle off");
    assert_eq!(toggled.state.phase, PlaybackPhase::Paused);
    assert_eq!(harness.ports.pause.load(Ordering::Relaxed), 2);
    let toggled = harness
        .control(&opened.key, PlaybackAction::Toggle)
        .await
        .expect("toggle on");
    assert_eq!(toggled.state.phase, PlaybackPhase::Playing);
    // one explicit Play above plus this toggle-through-play.
    assert_eq!(harness.ports.play.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn step_changes_entry_and_increments_generation() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let stepped = harness
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect("step");
    assert_eq!(stepped.key.generation, opened.key.generation + 1);
    assert_eq!(stepped.film.index, 1);
    assert_eq!(
        stepped.film.items[stepped.film.index as usize].entry_id.0,
        "v2"
    );
    // VWR-B15: the previous generation retires after the new one commits.
    harness.wait_for_releases(1).await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    // The old key is now dead.
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
}

#[tokio::test]
async fn step_failure_keeps_index_generation_and_film() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    // M8-R96 A: report the first restart so the session is controllable.
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    harness
        .ports
        .fail_next_resolve
        .store(true, Ordering::Relaxed);
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::StepNext).await,
        Err(DomainError::DriveNotFound)
    );
    let after = harness
        .control(&opened.key, PlaybackAction::Play)
        .await
        .expect("alive");
    assert_eq!(after.film.index, 0);
    assert_eq!(after.key.generation, 1);
    // M8-R23: the start of the new generation fails before any release.
    harness.ports.fail_start.store(true, Ordering::Relaxed);
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::StepNext).await,
        Err(DomainError::NetworkFailed)
    );
    let after = harness
        .control(&opened.key, PlaybackAction::Play)
        .await
        .expect("alive");
    assert_eq!(after.film.index, 0, "failed step must not move the film");
    assert_eq!(
        after.key.generation, 1,
        "failed step must not bump the generation"
    );
    assert_eq!(after.film.items.len(), 3);
}

#[tokio::test]
async fn step_at_first_and_last_reports_boundary_without_wrapping() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let resolve_before = harness.ports.resolve.load(Ordering::Relaxed);
    let at_first = harness
        .control(&opened.key, PlaybackAction::StepPrev)
        .await
        .expect("boundary ok");
    assert_eq!(at_first.film.index, 0, "no wrapping at the front");
    assert_eq!(at_first.key, opened.key);
    harness
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect("step 2");
    let key2 = replay_key(&opened.key, &opened.key.playback_id.0, "viewer-a", 2);
    let key3 = harness
        .control(&key2, PlaybackAction::StepNext)
        .await
        .expect("step 3")
        .key;
    let at_last = harness
        .control(&key3, PlaybackAction::StepNext)
        .await
        .expect("boundary ok");
    assert_eq!(at_last.film.index, 2, "no wrapping at the back");
    assert_eq!(at_last.key, key3);
    assert_eq!(
        harness.ports.resolve.load(Ordering::Relaxed),
        resolve_before + 2,
        "boundary steps must not hit the remote"
    );
}

#[tokio::test]
async fn reopen_in_same_window_increments_generation() {
    let harness = Harness::new().await;
    let first = harness.open("viewer-a", "v1").await.expect("first open");
    let second = harness.open("viewer-a", "v2").await.expect("second open");
    assert_eq!(second.key.generation, first.key.generation + 1);
    // The first key is dead once the window moved on.
    assert_eq!(
        harness.control(&first.key, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn two_sessions_are_independent() {
    let harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v2").await.expect("open b");
    assert_ne!(a.key, b.key);
    // M8-R96 A: both sessions report Loading until their first restart.
    for (key, duration_ms) in [(&a.key, a.state.duration_ms), (&b.key, b.state.duration_ms)] {
        harness
            .send_event(restart_state(key, PlaybackPhase::Playing, duration_ms))
            .await;
    }
    let paused_a = harness
        .control(&a.key, PlaybackAction::Pause)
        .await
        .expect("pause a");
    let still_b = harness
        .control(&b.key, PlaybackAction::Play)
        .await
        .expect("play b");
    assert_eq!(paused_a.state.phase, PlaybackPhase::Paused);
    assert_eq!(still_b.state.phase, PlaybackPhase::Playing);
    assert_eq!(
        still_b.film.index, 1,
        "B sits on v2 in the shared video list"
    );
    assert_eq!(
        paused_a.film.items[paused_a.film.index as usize].entry_id.0,
        "v1"
    );
    assert_eq!(
        still_b.film.items[still_b.film.index as usize].entry_id.0,
        "v2"
    );
}

#[tokio::test]
async fn closing_a_leaves_b_position_state_and_events_untouched() {
    let harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v2").await.expect("open b");
    // M8-R96 A: B's first restart arrives before the subscription, so B is
    // controllable and the subscription below only ever sees B's later tick.
    harness
        .send_event(restart_state(
            &b.key,
            PlaybackPhase::Playing,
            b.state.duration_ms,
        ))
        .await;
    let mut b_events = harness.subscribe(&b.key).await.expect("subscribe b");
    harness
        .control(&b.key, PlaybackAction::Pause)
        .await
        .expect("pause b");
    harness.close(&a.key).await.expect("close a");
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    // B keeps answering and its subscription still receives its own events.
    let b_state = harness
        .control(&b.key, PlaybackAction::Play)
        .await
        .expect("b alive");
    assert_eq!(b_state.state.phase, PlaybackPhase::Playing);
    harness.send_event(tick(&b.key, 12_000)).await;
    let event = with_timeout("b event", b_events.recv())
        .await
        .expect("delivered");
    assert_eq!(event.session, b.key);
    assert_eq!(event.position_ms, Some(12_000));
    assert_eq!(
        b_state.film.items[b_state.film.index as usize].entry_id.0,
        "v2"
    );
}

#[tokio::test]
async fn close_releases_the_controller_exactly_once() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    harness
        .history
        .record_progress(
            &opened.key,
            &entry("v1", MediaCategory::Video, Some("root")),
            5_000,
            60_000,
            ProgressReason::Pause,
        )
        .expect("mid progress");
    harness.close(&opened.key).await.expect("close");
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    // The Close flush wrote the final position once; the row exists.
    let rows = harness.store.rows_for("account-a");
    assert_eq!(rows.len(), 1);
    // Window close afterwards must not release a second time.
    with_timeout("close_window", harness.service.close_window("viewer-a")).await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn second_close_is_stale() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    harness.close(&opened.key).await.expect("first close");
    assert_eq!(
        harness.close(&opened.key).await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn close_window_closes_only_that_windows_session() {
    let harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v2").await.expect("open b");
    // M8-R96 A: B's first restart makes it controllable.
    harness
        .send_event(restart_state(
            &b.key,
            PlaybackPhase::Playing,
            b.state.duration_ms,
        ))
        .await;
    with_timeout("close_window", harness.service.close_window("viewer-a")).await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    assert_eq!(
        harness.control(&a.key, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
    let alive = harness
        .control(&b.key, PlaybackAction::Play)
        .await
        .expect("b alive");
    assert_eq!(alive.state.phase, PlaybackPhase::Playing);
}
