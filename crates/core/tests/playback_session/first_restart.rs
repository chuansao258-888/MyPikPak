pub use crate::playback_common::*;

use mypikpak_domain::playback::PlaybackPhase;

#[tokio::test]
async fn open_reports_loading_until_first_restart() {
    // M8-R96 A (restored by M8-R98b F1): before the player's first
    // PLAYBACK_RESTART, the open result and every bootstrap/snapshot report
    // `Loading` for a session's first player; the restart `StateChanged`
    // drives `Playing`, or `Paused` when the open started paused.
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    assert_eq!(opened.state.phase, PlaybackPhase::Loading);
    assert_eq!(
        harness
            .service
            .bootstrap("viewer-a")
            .expect("bootstrap")
            .opened
            .state
            .phase,
        PlaybackPhase::Loading
    );

    harness
        .send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
    let boot = harness.service.bootstrap("viewer-a").expect("bootstrap");
    assert_eq!(boot.opened.state.phase, PlaybackPhase::Playing);

    // Started-paused variant: the first restart of a paused start reports
    // `Paused`, never `Playing`.
    let second = harness.open("viewer-b", "v2").await.expect("open");
    assert_eq!(second.state.phase, PlaybackPhase::Loading);
    harness
        .send_event(restart_state(
            &second.key,
            PlaybackPhase::Paused,
            second.state.duration_ms,
        ))
        .await;
    let boot = harness.service.bootstrap("viewer-b").expect("bootstrap");
    assert_eq!(boot.opened.state.phase, PlaybackPhase::Paused);
}
