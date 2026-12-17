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
    playback::{EntryId, PlaybackAction, PlaybackPhase},
};
use playback_common::{Harness, restart_state};

#[tokio::test]
async fn image_session_never_calls_the_controller() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "p1").await.unwrap();
    let stepped = h
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .unwrap();
    assert_eq!(stepped.key.generation, 2);
    let selected = h
        .control(&stepped.key, PlaybackAction::Select(EntryId("p1".into())))
        .await
        .unwrap();
    assert_eq!(selected.key.generation, 3);
    h.close(&selected.key).await.unwrap();

    assert_eq!(h.ports.start.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.play.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.pause.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn image_play_pause_toggle_is_invalid_input() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "p1").await.unwrap();
    let before = h.service.bootstrap("viewer-1").unwrap();

    for action in [
        PlaybackAction::Play,
        PlaybackAction::Pause,
        PlaybackAction::Toggle,
    ] {
        assert_eq!(
            h.control(&opened.key, action).await,
            Err(DomainError::InvalidInput)
        );
    }

    let after = h.service.bootstrap("viewer-1").unwrap();
    assert_eq!(after.opened.key, before.opened.key);
    assert_eq!(after.opened.state, before.opened.state);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.play.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.pause.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn video_and_audio_still_use_the_controller() {
    let h = Harness::new().await;

    let video = h.open("viewer-v", "v1").await.unwrap();
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 1);
    // M8-R96 A: the first restart makes the fresh session controllable.
    h.send_event(restart_state(
        &video.key,
        PlaybackPhase::Playing,
        video.state.duration_ms,
    ))
    .await;
    let paused = h.control(&video.key, PlaybackAction::Pause).await.unwrap();
    assert_eq!(paused.state.phase, PlaybackPhase::Paused);
    let resumed = h.control(&video.key, PlaybackAction::Play).await.unwrap();
    assert_eq!(resumed.state.phase, PlaybackPhase::Playing);
    assert_eq!(h.ports.pause.load(Ordering::Relaxed), 1);
    assert_eq!(h.ports.play.load(Ordering::Relaxed), 1);
    h.close(&video.key).await.unwrap();
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 1);

    let audio = h.open("viewer-a", "a1").await.unwrap();
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 2);
    h.close(&audio.key).await.unwrap();
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn video_step_failure_keeps_old_session() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.ports.fail_next_start.store(true, Ordering::Release);

    let err = h
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect_err("failing start must surface");
    assert_eq!(err, DomainError::NetworkFailed);

    let boot = h.service.bootstrap("viewer-1").unwrap();
    assert_eq!(boot.opened.key, opened.key);
    assert_eq!(boot.opened.film.index, 0);
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 0);

    h.close(&opened.key).await.unwrap();
    assert!(!h.service.has_window("viewer-1"));
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn closing_an_image_session_releases_nothing() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "p1").await.unwrap();
    h.close(&opened.key).await.unwrap();

    assert!(!h.service.has_window("viewer-1"));
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 0);
    assert!(h.ports.released_keys.lock().unwrap().is_empty());
}
