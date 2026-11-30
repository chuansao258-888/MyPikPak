mod playback_common;

use std::sync::{Arc, atomic::Ordering};

use mypikpak_core::playback::PlayHistoryStore;
use mypikpak_domain::{
    error::DomainError,
    playback::{
        MediaCategory, PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase,
        PlaybackRate, PlaybackState, ProgressReason, TrackKind,
    },
};
use playback_common::{Harness, Latch, entry, restart_state, resumable_row, tick, with_timeout};

#[tokio::test]
async fn ticks_are_throttled_and_state_is_immediate() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut rx = h.subscribe(&opened.key).await.unwrap();

    h.clock.advance(1_000);
    h.send_event(tick(&opened.key, 1_000)).await;
    h.clock.advance(100);
    h.send_event(tick(&opened.key, 2_000)).await;
    h.clock.advance(100);
    h.send_event(tick(&opened.key, 3_000)).await;

    let first = with_timeout("first tick", rx.recv()).await.unwrap();
    assert_eq!(first.position_ms, Some(1_000));
    assert!(rx.try_recv().is_err(), "ticks within 250ms are throttled");

    // StateChanged is immediate even inside the 250ms window.
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::StateChanged,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Paused,
            position_ms: 3_000,
            duration_ms: 60_000,
            variant_id: Some("original".into()),
            ..Default::default()
        }),
        position_ms: Some(3_000),
        tracks: None,
        film: None,
    })
    .await;
    let paused = with_timeout("state immediate", rx.recv()).await.unwrap();
    assert_eq!(paused.kind, PlaybackEventKind::StateChanged);

    h.clock.advance(50);
    h.send_event(tick(&opened.key, 4_000)).await;
    let next = with_timeout("tick after 250ms", rx.recv()).await.unwrap();
    assert_eq!(next.position_ms, Some(4_000));
}

#[tokio::test]
async fn stale_generation_events_are_dropped_and_counted() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut rx = h.subscribe(&opened.key).await.unwrap();

    // Wrong generation
    let mut wrong_gen = opened.key.clone();
    wrong_gen.generation = 99;
    h.send_event(tick(&wrong_gen, 5_000)).await;

    // Old/unknown window
    let mut wrong_window = opened.key.clone();
    wrong_window.window_label = mypikpak_domain::playback::WindowLabel("viewer-old".into());
    h.send_event(tick(&wrong_window, 6_000)).await;

    // Closed session
    h.close(&opened.key).await.unwrap();
    h.send_event(tick(&opened.key, 7_000)).await;

    assert_eq!(h.service.stale_event_count(), 3);
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn close_during_seek_switch_or_refresh_releases_once() {
    for mode in ["seek", "switch", "refresh"] {
        let h = Harness::new().await;
        h.ports.m8b.set_variants(vec![
            mypikpak_domain::playback::MediaVariant {
                variant_id: "original".into(),
                label: mypikpak_domain::playback::VariantLabel::Original,
                selectable: true,
            },
            mypikpak_domain::playback::MediaVariant {
                variant_id: "720p".into(),
                label: mypikpak_domain::playback::VariantLabel::P720,
                selectable: true,
            },
        ]);
        let opened = h.open("viewer-1", "v1").await.unwrap();
        // M8-R96 A: the raced commands need the session past its first restart.
        h.send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
        let gate = Latch::new();
        match mode {
            "seek" => h.ports.m8b.gate_next_seek(Arc::clone(&gate)),
            "switch" => h.ports.m8b.gate_next_switch(Arc::clone(&gate)),
            _ => {
                h.ports.fail_refresh.store(true, Ordering::Release);
                h.send_event(PlaybackEvent {
                    session: opened.key.clone(),
                    kind: PlaybackEventKind::Failed,
                    state: Some(PlaybackState {
                        phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
                        position_ms: 1_000,
                        duration_ms: 60_000,
                        variant_id: Some("original".into()),
                        ..Default::default()
                    }),
                    position_ms: Some(1_000),
                    tracks: None,
                    film: None,
                })
                .await;
                h.ports.fail_refresh.store(false, Ordering::Release);
                h.ports.gate_next_refresh(Arc::clone(&gate));
            }
        }
        let svc = Arc::clone(&h.service);
        let key = opened.key.clone();
        let sid = h.session_id.clone();
        let task = tokio::spawn(async move {
            match mode {
                "seek" => svc.seek(&key, &sid, 5_000).await.map(|_| ()),
                "switch" => svc.switch_variant(&key, &sid, "720p").await.map(|_| ()),
                _ => svc.refresh_stream(&key, &sid).await.map(|_| ()),
            }
        });
        with_timeout("gate entered", gate.entered()).await;
        let svc_close = Arc::clone(&h.service);
        let close_task = tokio::spawn(async move { svc_close.close_window("viewer-1").await });
        tokio::task::yield_now().await;
        gate.finish();
        assert_eq!(
            with_timeout("op result", task).await.unwrap().unwrap_err(),
            DomainError::StaleSession
        );
        with_timeout("close", close_task).await.unwrap();
        let started = h.ports.m8b.started_with.lock().unwrap().len();
        let released = h.ports.released_keys.lock().unwrap().clone();
        assert_eq!(released.len(), started);
    }
}

#[tokio::test]
async fn account_change_during_switch_releases_both_streams_once() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(vec![
        mypikpak_domain::playback::MediaVariant {
            variant_id: "original".into(),
            label: mypikpak_domain::playback::VariantLabel::Original,
            selectable: true,
        },
        mypikpak_domain::playback::MediaVariant {
            variant_id: "720p".into(),
            label: mypikpak_domain::playback::VariantLabel::P720,
            selectable: true,
        },
    ]);
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the switch under test runs after the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.m8b.gate_next_switch(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let switch_task = tokio::spawn(async move { svc.switch_variant(&key, &sid, "720p").await });
    with_timeout("switch entered", gate.entered()).await;

    let _new_sid = h.relogin("account-b").await;
    let svc_close = Arc::clone(&h.service);
    let close_task = tokio::spawn(async move { svc_close.close_account("account-a").await });
    tokio::task::yield_now().await;
    gate.finish();
    let err = with_timeout("switch", switch_task)
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(
        err,
        DomainError::StaleSession | DomainError::SessionChanged
    ));
    with_timeout("close_account", close_task).await.unwrap();
    let started: Vec<_> = h
        .ports
        .m8b
        .started_with
        .lock()
        .unwrap()
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    let released = h.ports.released_keys.lock().unwrap().clone();
    assert_eq!(started, vec![opened.key.clone()]);
    assert_eq!(released, vec![opened.key]);
    assert_eq!(h.ports.m8b.switched_variants.lock().unwrap().len(), 1);
    assert!(!h.service.has_window("viewer-1"));
}

#[tokio::test]
async fn image_sessions_reject_video_commands() {
    let h = Harness::with_m8b_aux().await;
    let img = h.open("viewer-img", "p1").await.unwrap();
    assert_eq!(
        with_timeout("seek", h.service.seek(&img.key, &h.session_id, 0))
            .await
            .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(
        with_timeout(
            "rate",
            h.service
                .set_rate(&img.key, &h.session_id, PlaybackRate::R1_5),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(
        with_timeout(
            "volume",
            h.service.set_volume(&img.key, &h.session_id, 50, false),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(
        with_timeout(
            "switch",
            h.service
                .switch_variant(&img.key, &h.session_id, "original"),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(
        with_timeout(
            "track",
            h.service
                .select_track(&img.key, &h.session_id, TrackKind::Audio, None),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(
        with_timeout("subtitle", h.service.pick_subtitle(&img.key, &h.session_id),)
            .await
            .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(
        with_timeout("refresh", h.service.refresh_stream(&img.key, &h.session_id),)
            .await
            .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn resume_threshold_rule_at_start() {
    let h = Harness::new().await;
    let v1 = entry("v1", MediaCategory::Video, Some("root"));
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // 52_000 / 60_000 is within NEAR_END_MS (10_000), so recorded position resets to 0.
    h.history
        .record_progress(&opened.key, &v1, 52_000, 60_000, ProgressReason::Pause)
        .unwrap();
    h.close(&opened.key).await.unwrap();

    let reopened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(reopened.resume_from_ms, None);
    assert_eq!(reopened.state.position_ms, 0);

    // Below threshold: resumes at stored position.
    h.store
        .upsert("account-a", &resumable_row("v1", 20_000), 0)
        .unwrap();
    let resumed = h.open("viewer-2", "v1").await.unwrap();
    assert_eq!(resumed.resume_from_ms, Some(20_000));
    assert_eq!(resumed.state.position_ms, 20_000);
}
