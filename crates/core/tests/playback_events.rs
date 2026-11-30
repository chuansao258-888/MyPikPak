mod playback_common;
#[path = "playback_events/races.rs"]
mod races;

use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackId, PlaybackPhase, ProgressReason, SessionKey, WindowLabel},
};
use playback_common::*;
use std::sync::atomic::Ordering;

fn bump(key: &SessionKey, generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(key.playback_id.0.clone()),
        window_label: WindowLabel(key.window_label.0.clone()),
        generation,
    }
}

#[tokio::test]
async fn late_media_event_of_an_old_generation_is_dropped_and_counted() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    let stepped = harness
        .control(
            &opened.key,
            mypikpak_domain::playback::PlaybackAction::StepNext,
        )
        .await
        .expect("step");
    // A late callback still carrying the pre-step generation must die silently.
    harness.send_event(tick(&opened.key, 9_000)).await;
    assert_eq!(harness.service.stale_event_count(), 1);
    assert!(
        events.try_recv().is_err(),
        "old generation events are never delivered"
    );
    assert_eq!(
        harness
            .history
            .record_progress(
                &opened.key,
                &entry(
                    "v1",
                    mypikpak_domain::playback::MediaCategory::Video,
                    Some("root")
                ),
                9_000,
                60_000,
                ProgressReason::Tick
            )
            .expect("late record"),
        mypikpak_domain::playback::HistoryWriteVerdict::StaleSession,
        "the old session no longer exists in history either"
    );
    // The live generation still flows.
    harness.send_event(tick(&stepped.key, 4_000)).await;
    let event = with_timeout("live event", events.recv())
        .await
        .expect("received");
    assert_eq!(event.session, stepped.key);
    assert_eq!(harness.service.stale_event_count(), 1);
}

#[tokio::test]
async fn events_go_only_to_the_owner_subscription() {
    let harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v2").await.expect("open b");
    // M8-R96 A: A's first restart lands before the subscriptions exist, so
    // the session is controllable and the subscription below still sees only
    // the later tick.
    harness
        .send_event(restart_state(
            &a.key,
            PlaybackPhase::Playing,
            a.state.duration_ms,
        ))
        .await;
    let mut a_events = harness.subscribe(&a.key).await.expect("subscribe a");
    let mut b_events = harness.subscribe(&b.key).await.expect("subscribe b");
    harness.send_event(tick(&a.key, 8_000)).await;
    let event = with_timeout("a event", a_events.recv())
        .await
        .expect("received");
    assert_eq!(event.session, a.key);
    assert_eq!(event.position_ms, Some(8_000));
    assert!(
        b_events.try_recv().is_err(),
        "B receives nothing of A's traffic"
    );
    // M8A-17: the event updated A's state...
    let state_a = harness
        .control(&a.key, mypikpak_domain::playback::PlaybackAction::Pause)
        .await
        .expect("pause a");
    assert_eq!(state_a.state.position_ms, 8_000);
    // ...and recorded A's history; B keeps only its M8-R27 open row.
    let rows = harness.store.rows_for("account-a");
    assert_eq!(rows.len(), 2);
    let row_a = rows.iter().find(|r| r.entry_id.0 == "v1").expect("A row");
    assert_eq!(row_a.position_ms, 8_000);
    let row_b = rows.iter().find(|r| r.entry_id.0 == "v2").expect("B row");
    assert_eq!(row_b.position_ms, 0, "B received nothing of A's traffic");
}

#[tokio::test]
async fn replaced_subscription_receives_nothing_more() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut first = harness
        .subscribe(&opened.key)
        .await
        .expect("first subscribe");
    let mut second = harness
        .subscribe(&opened.key)
        .await
        .expect("replace subscribe");
    harness.send_event(tick(&opened.key, 3_000)).await;
    assert!(
        first.try_recv().is_err(),
        "the replaced subscription is dead"
    );
    let event = with_timeout("second event", second.recv())
        .await
        .expect("received");
    assert_eq!(event.position_ms, Some(3_000));
}

#[tokio::test]
async fn account_switch_closes_all_sessions_and_releases_once() {
    let mut harness = Harness::new().await;
    let a = harness.open("viewer-a", "v1").await.expect("open a");
    let b = harness.open("viewer-b", "v2").await.expect("open b");
    let mut a_events = harness.subscribe(&a.key).await.expect("subscribe a");
    let mut b_events = harness.subscribe(&b.key).await.expect("subscribe b");
    // Composition root: switch accounts, then close everything of the old one.
    let _new_session = harness.switch_account("account-b").await;
    with_timeout("close_account", harness.service.close_account("account-a")).await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 2);
    // Old keys are dead for every entry point (M8A-14).
    assert_eq!(
        harness
            .control(&a.key, mypikpak_domain::playback::PlaybackAction::Play)
            .await,
        Err(DomainError::StaleSession)
    );
    assert_eq!(harness.close(&b.key).await, Err(DomainError::StaleSession));
    // Late events of the closed account: zero delivery, counted.
    harness.send_event(tick(&a.key, 20_000)).await;
    harness.send_event(tick(&b.key, 21_000)).await;
    assert_eq!(harness.service.stale_event_count(), 2);
    assert!(a_events.try_recv().is_err());
    assert!(b_events.try_recv().is_err());
    // A re-run of the close path must not release a third or fourth time.
    with_timeout(
        "close_account again",
        harness.service.close_account("account-a"),
    )
    .await;
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 2);
    // The new account opens its own session in the same window. M8-R96 A:
    // the fresh open reports `Loading` until its first restart.
    let fresh = harness.open("viewer-a", "v3").await.expect("fresh open");
    assert_eq!(fresh.state.phase, PlaybackPhase::Loading);
    assert_ne!(
        fresh.key.playback_id, a.key.playback_id,
        "a fresh id per open"
    );
}

#[tokio::test]
async fn failed_link_event_refreshes_and_bumps_generation() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    let link_expired = mypikpak_domain::playback::PlaybackEvent {
        session: opened.key.clone(),
        kind: mypikpak_domain::playback::PlaybackEventKind::Failed,
        state: Some(mypikpak_domain::playback::PlaybackState {
            phase: PlaybackPhase::Failed(mypikpak_domain::playback::PlaybackFailure::LinkExpired),
            position_ms: 10_000,
            duration_ms: 60_000,
            variant_id: Some("original".into()),
            ..Default::default()
        }),
        position_ms: Some(10_000),
        tracks: None,
        film: None,
    };
    harness.send_event(link_expired).await;
    // M8-R56 + M8A-21: open fetched the initial grant (1), then StreamExpired refreshes once (2).
    assert_eq!(harness.ports.refresh.load(Ordering::Relaxed), 2);
    assert_eq!(bump(&opened.key, 2), {
        let _failed = with_timeout("failed event", events.recv())
            .await
            .expect("failed delivered");
        let _reconnecting = with_timeout("reconnecting event", events.recv())
            .await
            .expect("reconnecting delivered");
        let replay = with_timeout("replay event", events.recv())
            .await
            .expect("replay delivered");
        replay.session
    });
    let state = harness
        .control(
            &bump(&opened.key, 2),
            mypikpak_domain::playback::PlaybackAction::Pause,
        )
        .await
        .expect("new generation controls");
    assert_eq!(state.state.phase, PlaybackPhase::Paused);
    assert_eq!(
        state.state.position_ms, 10_000,
        "reconnect keeps the position"
    );
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn reconnect_emits_reconnecting_then_playing() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    harness.send_event(link_expired(&opened.key, 20_000)).await;
    // M8-R25: Failed -> Reconnecting -> Playing, delivered in order.
    let failed = with_timeout("failed", events.recv()).await.expect("failed");
    assert_eq!(
        failed.kind,
        mypikpak_domain::playback::PlaybackEventKind::Failed
    );
    let reconnecting = with_timeout("reconnecting", events.recv())
        .await
        .expect("reconnecting");
    assert_eq!(
        reconnecting.state.expect("state").phase,
        PlaybackPhase::Reconnecting
    );
    assert_eq!(reconnecting.session, opened.key);
    let playing = with_timeout("playing", events.recv())
        .await
        .expect("playing");
    assert_eq!(
        playing.session,
        bump(&opened.key, 2),
        "M8-R13 new generation"
    );
    assert_eq!(playing.state.expect("state").phase, PlaybackPhase::Playing);
    assert_eq!(
        playing.position_ms,
        Some(20_000),
        "position kept across the replay"
    );
    assert_eq!(harness.ports.refresh.load(Ordering::Relaxed), 2);
    // M8-R23: the old generation was released only after the new one started.
    assert_eq!(harness.ports.start.load(Ordering::Relaxed), 2);
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn reconnect_failure_is_failed_link_expired_with_position_kept() {
    // (a) refresh fails: back to Failed(LinkExpired), old generation alive (M8-R25).
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    harness.ports.fail_refresh.store(true, Ordering::Relaxed);
    harness.send_event(link_expired(&opened.key, 20_000)).await;
    let _failed = with_timeout("failed", events.recv()).await.expect("failed");
    let _reconnecting = with_timeout("reconnecting", events.recv())
        .await
        .expect("reconnecting");
    let back = with_timeout("back to failed", events.recv())
        .await
        .expect("failed again");
    assert_eq!(
        back.state.expect("state").phase,
        PlaybackPhase::Failed(mypikpak_domain::playback::PlaybackFailure::LinkExpired)
    );
    assert_eq!(back.position_ms, Some(20_000), "position kept");
    assert_eq!(
        harness.ports.start.load(Ordering::Relaxed),
        1,
        "no new generation started"
    );
    assert_eq!(
        harness.ports.release.load(Ordering::Relaxed),
        0,
        "old generation never released"
    );
    assert_eq!(
        harness
            .control(&opened.key, mypikpak_domain::playback::PlaybackAction::Play)
            .await
            .unwrap_err(),
        DomainError::InvalidInput,
        "M8-R72: Play is rejected in Failed(LinkExpired)"
    );
    let boot = harness
        .service
        .bootstrap("viewer-a")
        .expect("old generation alive");
    assert_eq!(boot.opened.key, opened.key);
    assert_eq!(boot.opened.state.position_ms, 20_000);

    // (b) refresh ok but the new start fails: same outcome, position kept.
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "v1").await.expect("open");
    let mut events = harness.subscribe(&opened.key).await.expect("subscribe");
    harness.ports.fail_next_start.store(true, Ordering::Relaxed);
    harness.send_event(link_expired(&opened.key, 25_000)).await;
    let _failed = with_timeout("failed", events.recv()).await.expect("failed");
    let _reconnecting = with_timeout("reconnecting", events.recv())
        .await
        .expect("reconnecting");
    let back = with_timeout("failed again", events.recv())
        .await
        .expect("failed again");
    assert_eq!(
        back.state.expect("state").phase,
        PlaybackPhase::Failed(mypikpak_domain::playback::PlaybackFailure::LinkExpired)
    );
    assert_eq!(
        back.position_ms,
        Some(25_000),
        "position kept after start failure"
    );
    assert_eq!(harness.ports.release.load(Ordering::Relaxed), 0);
    assert_eq!(
        harness
            .control(&opened.key, mypikpak_domain::playback::PlaybackAction::Play)
            .await
            .unwrap_err(),
        DomainError::InvalidInput,
        "M8-R72: Play is rejected in Failed(LinkExpired)"
    );
    let boot = harness
        .service
        .bootstrap("viewer-a")
        .expect("old generation alive");
    assert_eq!(boot.opened.key, opened.key);
    assert_eq!(boot.opened.state.position_ms, 25_000);
}

fn link_expired(key: &SessionKey, position_ms: u64) -> mypikpak_domain::playback::PlaybackEvent {
    mypikpak_domain::playback::PlaybackEvent {
        session: key.clone(),
        kind: mypikpak_domain::playback::PlaybackEventKind::Failed,
        state: Some(mypikpak_domain::playback::PlaybackState {
            phase: PlaybackPhase::Failed(mypikpak_domain::playback::PlaybackFailure::LinkExpired),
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
