use super::kit::{DEMO_VIDEO, bounded, bumped, harness, link_expired, tick};
use crate::playback::{Counts, PlaybackScenario, SYNTHETIC_ACCOUNT};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        HistoryClearScope, HistoryFilter, HistoryWriteVerdict, PlaybackAction, PlaybackEvent,
        PlaybackEventKind, PlaybackFailure, PlaybackPhase, PlaybackState, ProgressReason,
    },
};
// ------------------------------------------------------------------ scenarios

#[tokio::test]
async fn image_ok() {
    let harness = harness(PlaybackScenario::ImageOk).await;
    let opened = harness.open("viewer-a", "demo-image").await.expect("open");
    assert_eq!(opened.state.phase, PlaybackPhase::Playing);
    assert_eq!(opened.resume_from_ms, None, "images never resume");
    assert_eq!(opened.film.items.len(), 2, "both fixture images are listed");
    // M8-R27: opening an image writes its 0/0 row; M8-R22: a tick afterwards
    // still records no progress, so the row stays at zero.
    harness.event(tick(&opened.key, 10_000)).await;
    let rows = harness.fake.history.rows_for(SYNTHETIC_ACCOUNT);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_id.0, "demo-image");
    assert_eq!((rows[0].position_ms, rows[0].duration_ms), (0, 0));
    let counts = harness.fake.counts();
    assert_eq!(
        (counts.resolve, counts.entry, counts.siblings, counts.start),
        (1, 1, 1, 0)
    );
}

#[tokio::test]
async fn image_load_fail_once() {
    let harness = harness(PlaybackScenario::ImageLoadFailOnce).await;
    assert_eq!(
        harness.open("viewer-a", "demo-image").await,
        Err(DomainError::SourceUnreadable),
        "frame 199: the first image read fails"
    );
    let retry = harness
        .open("viewer-a", "demo-image")
        .await
        .expect("frame 200: the retry succeeds");
    assert_eq!(retry.state.phase, PlaybackPhase::Playing);
    assert_eq!(harness.fake.counts().resolve, 2);
    // The failed attempt created no session: the retry owns the window fresh.
    assert_eq!(retry.key.generation, 1);
    assert_eq!(harness.fake.counts().release, 0);
}

#[tokio::test]
async fn image_single_item() {
    let harness = harness(PlaybackScenario::ImageSingleItem).await;
    let opened = harness.open("viewer-a", "demo-image").await.expect("open");
    assert_eq!(opened.film.items.len(), 1, "frame 201 single-item film");
    let stepped = harness
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .expect("boundary ok");
    assert_eq!(stepped.film.index, 0, "no wrapping beyond the single item");
    assert_eq!(stepped.key, opened.key, "a boundary step changes nothing");
    assert_eq!(
        harness.fake.counts().resolve,
        1,
        "boundary steps stay local"
    );
}

#[tokio::test]
async fn stream_expired() {
    let harness = harness(PlaybackScenario::StreamExpired).await;
    let opened = harness.open("viewer-a", DEMO_VIDEO).await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    harness.event(link_expired(&opened.key, 20_000)).await;
    // Frame 194: 1 grant on open, then 1 failed refresh on reconnect.
    assert_eq!(harness.fake.counts().refresh, 2);
    let delivered = bounded(events.recv()).await.expect("failed delivered");
    assert_eq!(delivered.kind, PlaybackEventKind::Failed);
    assert_eq!(
        delivered.state.as_ref().expect("failed state").phase,
        PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
        "a failed refresh keeps the session failed without retry storms (ERR-03)"
    );
    assert_eq!(
        harness.fake.counts().release,
        0,
        "no generation change on failure"
    );
    assert_eq!(harness.fake.counts().refresh, 2, "no retry storm");
}

#[tokio::test]
async fn reconnect_ok() {
    let harness = harness(PlaybackScenario::ReconnectOk).await;
    let opened = harness.open("viewer-a", DEMO_VIDEO).await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    harness.event(link_expired(&opened.key, 20_000)).await;
    // Frames 195 -> 196: Failed -> Reconnecting -> new generation (M8-R25).
    assert_eq!(harness.fake.counts().refresh, 2);
    let failed = bounded(events.recv()).await.expect("failed delivered");
    assert_eq!(failed.kind, PlaybackEventKind::Failed);
    let reconnecting = bounded(events.recv())
        .await
        .expect("reconnecting delivered");
    assert_eq!(
        reconnecting.state.expect("state").phase,
        PlaybackPhase::Reconnecting
    );
    let replay = bounded(events.recv()).await.expect("replay event");
    assert_eq!(replay.kind, PlaybackEventKind::StateChanged);
    assert_eq!(replay.session, bumped(&opened.key), "M8-R13 new generation");
    let released = harness.fake.released_keys.lock().unwrap().clone();
    assert_eq!(released, vec![opened.key.clone()]);
    let state = harness
        .control(&replay.session, PlaybackAction::Pause)
        .await
        .expect("new generation controls");
    assert_eq!(state.state.phase, PlaybackPhase::Paused);
    assert_eq!(
        state.state.position_ms, 20_000,
        "reconnect keeps the position"
    );
    assert_eq!(
        harness.control(&opened.key, PlaybackAction::Play).await,
        Err(DomainError::StaleSession),
        "the pre-reconnect key is dead"
    );
    assert_eq!(harness.fake.counts().start, 2);
}

#[tokio::test]
async fn resume_available() {
    let harness = harness(PlaybackScenario::ResumeAvailable).await;
    let opened = harness.open("viewer-a", DEMO_VIDEO).await.expect("open");
    assert_eq!(opened.resume_from_ms, Some(15_000), "frame 30 resume");
    assert_eq!(opened.state.position_ms, 15_000);
    let counts = harness.fake.counts();
    assert_eq!(
        (counts.resolve, counts.entry, counts.siblings),
        (1, 1, 1),
        "the resume read stays in the local history store"
    );
}

#[tokio::test]
async fn history_seeded_both_statuses() {
    let harness = harness(PlaybackScenario::HistorySeededBothStatuses).await;
    let all = harness
        .history
        .list(&harness.session_id, HistoryFilter::All)
        .expect("list");
    assert_eq!(all.len(), 2);
    let resumable = harness
        .history
        .list(&harness.session_id, HistoryFilter::Resumable)
        .expect("list");
    let unavailable = harness
        .history
        .list(&harness.session_id, HistoryFilter::Unavailable)
        .expect("list");
    assert_eq!(
        (resumable.len(), unavailable.len()),
        (1, 1),
        "one resumable video and one unavailable audio row"
    );
    assert_eq!(resumable[0].entry_id.0, DEMO_VIDEO);
    assert_eq!(unavailable[0].entry_id.0, "demo-audio");
}

#[tokio::test]
async fn late_progress_after_clear() {
    let harness = harness(PlaybackScenario::LateProgressAfterClear).await;
    let opened = harness.open("viewer-a", DEMO_VIDEO).await.expect("open");
    harness.event(tick(&opened.key, 30_000)).await;
    let (token, affected) = harness
        .history
        .issue_clear_token(&harness.session_id, HistoryClearScope::All)
        .expect("issue");
    assert_eq!(affected, 1);
    harness
        .history
        .clear(&harness.session_id, HistoryClearScope::All, &token)
        .expect("clear");
    // The late progress of the cleared session must not resurrect a row.
    assert_eq!(
        harness
            .history
            .record_progress(
                &opened.key,
                &harness.video(),
                40_000,
                60_000,
                ProgressReason::Tick
            )
            .expect("late record"),
        HistoryWriteVerdict::StaleSession
    );
    assert!(harness.fake.history.rows_for(SYNTHETIC_ACCOUNT).is_empty());
    // A session opened after the clear takes the new epoch and writes again.
    let fresh = harness
        .open("viewer-b", "demo-video-2")
        .await
        .expect("reopen");
    harness.event(tick(&fresh.key, 5_000)).await;
    let rows = harness.fake.history.rows_for(SYNTHETIC_ACCOUNT);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_id.0, "demo-video-2");
    assert_eq!(rows[0].position_ms, 5_000);
}

#[tokio::test]
async fn cross_window_ownership() {
    let harness = harness(PlaybackScenario::CrossWindowOwnership).await;
    let a = harness.open("viewer-a", DEMO_VIDEO).await.expect("open a");
    let b = harness
        .open("viewer-b", "demo-audio")
        .await
        .expect("open b");
    let mut a_events = harness.subscribe(&a.key).await.expect("sub a");
    let mut b_events = harness.subscribe(&b.key).await.expect("sub b");
    harness.event(tick(&a.key, 10_000)).await;
    assert!(
        bounded(a_events.recv()).await.is_some(),
        "A received its own event"
    );
    assert!(b_events.try_recv().is_err(), "B never sees A's traffic");
    bounded(harness.service.close(&a.key, &harness.session_id))
        .await
        .expect("close a");
    assert_eq!(harness.fake.counts().release, 1);
    let alive = harness
        .control(&b.key, PlaybackAction::Play)
        .await
        .expect("B untouched by closing A");
    assert_eq!(alive.state.phase, PlaybackPhase::Playing);
    harness.event(tick(&b.key, 25_000)).await;
    assert_eq!(
        bounded(b_events.recv()).await.expect("b event").position_ms,
        Some(25_000)
    );
}

#[tokio::test]
async fn each_scenario_has_its_documented_effect() {
    // The umbrella table: every variant must produce its distinct observable
    // first-open outcome, so a scenario that silently does nothing fails here.
    let scenarios = [
        (PlaybackScenario::ImageOk, "demo-image"),
        (PlaybackScenario::ImageLoadFailOnce, "demo-image"),
        (PlaybackScenario::ImageSingleItem, "demo-image"),
        (PlaybackScenario::StreamExpired, DEMO_VIDEO),
        (PlaybackScenario::ReconnectOk, DEMO_VIDEO),
        (PlaybackScenario::ResumeAvailable, DEMO_VIDEO),
        (PlaybackScenario::HistorySeededBothStatuses, DEMO_VIDEO),
        (PlaybackScenario::LateProgressAfterClear, DEMO_VIDEO),
        (PlaybackScenario::CrossWindowOwnership, DEMO_VIDEO),
    ];
    for (scenario, entry) in scenarios {
        let harness = harness(scenario).await;
        let result = harness.open("viewer-a", entry).await;
        match scenario {
            PlaybackScenario::ImageLoadFailOnce => {
                assert_eq!(result, Err(DomainError::SourceUnreadable), "{scenario:?}");
            }
            _ => {
                let opened =
                    result.unwrap_or_else(|error| panic!("{scenario:?} must open: {error:?}"));
                let expect_resume = matches!(
                    scenario,
                    PlaybackScenario::ResumeAvailable
                        | PlaybackScenario::LateProgressAfterClear
                        | PlaybackScenario::HistorySeededBothStatuses
                );
                assert_eq!(
                    opened.resume_from_ms.is_some(),
                    expect_resume,
                    "{scenario:?}"
                );
                let counts = harness.fake.counts();
                assert!(counts.resolve >= 1, "{scenario:?} must resolve");
                let expected_starts = usize::from(entry == DEMO_VIDEO);
                assert_eq!(
                    counts.start, expected_starts,
                    "{scenario:?} controller start count"
                );
            }
        }
    }
}

#[tokio::test]
async fn call_counters_are_exact() {
    let harness = harness(PlaybackScenario::ImageOk).await;
    let opened = harness.open("viewer-a", DEMO_VIDEO).await.expect("open");
    harness.event(tick(&opened.key, 5_000)).await;
    harness
        .control(&opened.key, PlaybackAction::Toggle)
        .await
        .expect("toggle pauses the playing video");
    bounded(harness.service.close(&opened.key, &harness.session_id))
        .await
        .expect("close");
    assert_eq!(
        harness.fake.counts(),
        Counts {
            resolve: 1,
            refresh: 1,
            entry: 1,
            siblings: 1,
            play: 0,
            pause: 1,
            start: 1,
            release: 1,
            ..Counts::default()
        }
    );
}

#[tokio::test]
async fn auto_restart_can_be_turned_off_to_observe_loading() {
    // M8-R98b F2 off-switch: with the synthetic first restart suppressed,
    // the session stays `Loading` and the command gate rejects it until the
    // restart event is delivered manually.
    let harness = harness(PlaybackScenario::ImageOk).await;
    harness.set_auto_restart(false);
    let opened = harness.open("viewer-a", DEMO_VIDEO).await.expect("open");
    assert_eq!(opened.state.phase, PlaybackPhase::Loading);
    assert_eq!(
        harness
            .control(&opened.key, PlaybackAction::Play)
            .await
            .err(),
        Some(DomainError::InvalidInput),
        "commands stay gated before the first restart"
    );

    harness
        .event(PlaybackEvent {
            session: opened.key.clone(),
            kind: PlaybackEventKind::StateChanged,
            state: Some(PlaybackState {
                phase: PlaybackPhase::Playing,
                position_ms: 0,
                duration_ms: 60_000,
                ..Default::default()
            }),
            position_ms: Some(0),
            tracks: None,
            film: None,
        })
        .await;
    let resumed = harness
        .control(&opened.key, PlaybackAction::Play)
        .await
        .expect("play after the manual first restart");
    assert_eq!(resumed.state.phase, PlaybackPhase::Playing);
}
