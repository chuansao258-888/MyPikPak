pub use crate::playback_common::*;

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, PlaybackAction, PlaybackPhase},
};
use std::sync::atomic::Ordering;

fn counts(ports: &TestPorts) -> (usize, usize, usize, usize) {
    (
        ports.resolve.load(Ordering::Relaxed),
        ports.start.load(Ordering::Relaxed),
        ports.release.load(Ordering::Relaxed),
        ports.play.load(Ordering::Relaxed),
    )
}

#[tokio::test]
async fn select_jumps_inside_the_queue_and_increments_generation() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let selected = harness
        .control(&opened.key, PlaybackAction::Select(EntryId("v3".into())))
        .await
        .expect("select v3");
    assert_eq!(selected.key.generation, opened.key.generation + 1);
    assert_eq!(selected.film.index, 2);
    assert_eq!(selected.film.items[2].entry_id.0, "v3");
    // M8-R28: same semantics as a step — new generation, old key dead.
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    harness.wait_for_releases(1).await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
    let back = harness
        .control(&selected.key, PlaybackAction::Select(EntryId("v1".into())))
        .await
        .expect("select back");
    assert_eq!(back.film.index, 0);
    assert_eq!(back.key.generation, selected.key.generation + 1);
}

#[tokio::test]
async fn select_outside_the_queue_is_invalid_input_and_side_effect_free() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let before = counts(&harness.ports);
    // "deep" lives in another folder, so it is not part of this queue.
    assert_eq!(
        harness
            .control(&opened.key, PlaybackAction::Select(EntryId("deep".into())))
            .await,
        Err(DomainError::InvalidInput)
    );
    assert_eq!(counts(&harness.ports), before, "zero side effects");
    // M8-R96 A: after the first restart the untouched session is controllable.
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    let alive = harness
        .control(&opened.key, PlaybackAction::Play)
        .await
        .expect("session untouched");
    assert_eq!(alive.key, opened.key);
}

#[tokio::test]
async fn select_of_the_current_item_is_a_no_op() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let before = counts(&harness.ports);
    let same = harness
        .control(&opened.key, PlaybackAction::Select(EntryId("v1".into())))
        .await
        .expect("no-op select");
    assert_eq!(same.key, opened.key, "no new generation");
    assert_eq!(same.film.index, 0);
    // No controller call and no remote call happened for the no-op.
    assert_eq!(counts(&harness.ports), before);
}

#[tokio::test]
async fn select_failure_keeps_the_old_generation() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    harness
        .ports
        .fail_next_resolve
        .store(true, Ordering::Relaxed);
    assert_eq!(
        harness
            .control(&opened.key, PlaybackAction::Select(EntryId("v3".into())))
            .await,
        Err(DomainError::DriveNotFound)
    );
    // M8-R96 A: the old generation gets its first restart, then stays
    // controllable after the failed select.
    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    let alive = harness
        .control(&opened.key, PlaybackAction::Play)
        .await
        .expect("old generation alive");
    assert_eq!(alive.key, opened.key);
    assert_eq!(alive.film.index, 0);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 1);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn step_old_release_error_still_commits_the_new_generation() {
    // M8A-44: after the new generation started, a failing release of the old
    // one cannot undo the step; the commit continues.
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    harness
        .ports
        .fail_next_release
        .store(true, Ordering::Relaxed);
    let stepped = harness
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect("commit continues despite the old release error");
    assert_eq!(stepped.key.generation, opened.key.generation + 1);
    assert_eq!(stepped.film.index, 1);
    harness.wait_for_releases(1).await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    let alive = harness
        .control(&stepped.key, PlaybackAction::Play)
        .await
        .expect("new generation is live");
    assert_eq!(alive.key, stepped.key);
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::Play).await,
        Err(DomainError::StaleSession)
    );
}
