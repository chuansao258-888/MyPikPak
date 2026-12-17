#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use std::sync::{Arc, atomic::Ordering};

use mypikpak_core::playback::SubtitleStart;
use mypikpak_domain::{
    error::DomainError,
    playback::{
        MediaTrack, MediaVariant, PlaybackAction, PlaybackEvent, PlaybackEventKind,
        PlaybackFailure, PlaybackPhase, PlaybackRate, PlaybackState, TrackKind, VariantLabel,
    },
};
use playback_common::{Harness, Latch, restart_state, tick, with_timeout};

fn two_variants() -> Vec<MediaVariant> {
    vec![
        MediaVariant {
            variant_id: "original".into(),
            label: VariantLabel::Original,
            selectable: true,
        },
        MediaVariant {
            variant_id: "720p".into(),
            label: VariantLabel::P720,
            selectable: true,
        },
    ]
}

#[tokio::test]
async fn switch_uses_latest_position() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: switch only runs after the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.gate_next_refresh(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let switch_task = tokio::spawn(async move { svc.switch_variant(&key, &sid, "720p").await });
    with_timeout("grant entered", gate.entered()).await;

    // Ticks arrive while grant request is in flight.
    h.send_event(tick(&opened.key, 44_444)).await;
    gate.finish();

    let res = with_timeout("switch done", switch_task)
        .await
        .unwrap()
        .unwrap();
    assert!(!res.fell_back);
    let switched = h.ports.m8b.switched_variants.lock().unwrap();
    assert_eq!(switched.len(), 1);
    assert_eq!(switched[0].1.position_ms, 44_444);
}

#[tokio::test]
async fn controller_state_merges_only_phase_position_duration() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    with_timeout(
        "rate",
        h.service
            .set_rate(&opened.key, &h.session_id, PlaybackRate::R2_0),
    )
    .await
    .unwrap();
    with_timeout(
        "vol",
        h.service.set_volume(&opened.key, &h.session_id, 55, true),
    )
    .await
    .unwrap();

    // Controller sends default state fields (R1_0, 100, false, None variant) on StateChanged & Failed.
    for (kind, phase, pos, dur) in [
        (
            PlaybackEventKind::StateChanged,
            PlaybackPhase::Paused,
            11_000,
            70_000,
        ),
        (
            PlaybackEventKind::Failed,
            PlaybackPhase::Failed(PlaybackFailure::MediaUnavailable),
            12_000,
            70_000,
        ),
    ] {
        h.send_event(PlaybackEvent {
            session: opened.key.clone(),
            kind,
            state: Some(PlaybackState {
                phase,
                position_ms: pos,
                duration_ms: dur,
                variant_id: None,
                ..Default::default()
            }),
            position_ms: Some(pos),
            tracks: None,
            film: None,
        })
        .await;
        let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
        assert_eq!(state.phase, phase);
        assert_eq!(state.position_ms, pos);
        assert_eq!(state.duration_ms, dur);
        assert_eq!(state.rate, PlaybackRate::R2_0);
        assert_eq!(state.volume, 55);
        assert!(state.muted);
        assert_eq!(state.variant_id.as_deref(), Some("original"));
    }
}

#[tokio::test]
async fn tracks_changed_merges_selection() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let tracks = vec![
        MediaTrack {
            track_id: "a2".into(),
            kind: TrackKind::Audio,
            label: "Japanese".into(),
            language: Some("ja".into()),
            embedded: true,
            ff_index: Some(1),
            forced: false,
        },
        MediaTrack {
            track_id: "s2".into(),
            kind: TrackKind::Subtitle,
            label: "English".into(),
            language: Some("en".into()),
            embedded: true,
            ff_index: Some(1),
            forced: false,
        },
    ];
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::TracksChanged,
        state: Some(PlaybackState {
            audio_track: Some("a2".into()),
            subtitle_track: Some("s2".into()),
            tracks: tracks.clone(),
            ..Default::default()
        }),
        position_ms: None,
        tracks: Some(tracks.clone()),
        film: None,
    })
    .await;

    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert_eq!(state.tracks, tracks);
    assert_eq!(state.audio_track.as_deref(), Some("a2"));
    assert_eq!(state.subtitle_track.as_deref(), Some("s2"));
}

#[tokio::test]
async fn phase_precondition_table() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();

    for blocked in [
        PlaybackPhase::Loading,
        PlaybackPhase::Reconnecting,
        PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
    ] {
        h.send_event(PlaybackEvent {
            session: opened.key.clone(),
            kind: PlaybackEventKind::StateChanged,
            state: Some(PlaybackState {
                phase: blocked,
                position_ms: 1_000,
                duration_ms: 60_000,
                ..Default::default()
            }),
            position_ms: Some(1_000),
            tracks: None,
            film: None,
        })
        .await;

        assert_eq!(
            h.control(&opened.key, PlaybackAction::Play)
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
        assert_eq!(
            h.control(&opened.key, PlaybackAction::Pause)
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
        assert_eq!(
            h.control(&opened.key, PlaybackAction::Toggle)
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
        assert_eq!(
            with_timeout("seek", h.service.seek(&opened.key, &h.session_id, 2_000))
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
        assert_eq!(
            with_timeout(
                "switch",
                h.service.switch_variant(&opened.key, &h.session_id, "720p"),
            )
            .await
            .unwrap_err(),
            DomainError::InvalidInput
        );
    }
    assert_eq!(h.ports.play.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.pause.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.m8b.seek_calls.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.m8b.switch_variant_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn play_after_ended_restarts_from_zero() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::StateChanged,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Ended,
            position_ms: 60_000,
            duration_ms: 60_000,
            ..Default::default()
        }),
        position_ms: Some(60_000),
        tracks: None,
        film: None,
    })
    .await;

    let played = h.control(&opened.key, PlaybackAction::Play).await.unwrap();
    assert_eq!(played.state.phase, PlaybackPhase::Playing);
    assert_eq!(played.state.position_ms, 0);
    assert_eq!(
        *h.ports.m8b.seeks.lock().unwrap(),
        vec![(opened.key.clone(), 0)]
    );
    assert_eq!(h.ports.play.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn tracks_and_subtitle_are_carried_to_the_new_stream() {
    let h = Harness::with_m8b_aux().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the carried-over switch needs the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::TracksChanged,
        state: None,
        position_ms: None,
        tracks: Some(vec![MediaTrack {
            track_id: "a1".into(),
            kind: TrackKind::Audio,
            label: "Audio 1".into(),
            language: None,
            embedded: true,
            ff_index: Some(1),
            forced: false,
        }]),
        film: None,
    })
    .await;
    with_timeout(
        "select audio",
        h.service.select_track(
            &opened.key,
            &h.session_id,
            TrackKind::Audio,
            Some("a1".into()),
        ),
    )
    .await
    .unwrap();
    let sub = with_timeout(
        "pick sub",
        h.service.pick_subtitle(&opened.key, &h.session_id),
    )
    .await
    .unwrap()
    .unwrap();

    // Switch variant carries audio_track & local SubtitleStart.
    with_timeout(
        "switch",
        h.service.switch_variant(&opened.key, &h.session_id, "720p"),
    )
    .await
    .unwrap();
    {
        let switched = h.ports.m8b.switched_variants.lock().unwrap();
        assert_eq!(switched[0].1.audio_track.as_deref(), Some("a1"));
        assert!(matches!(
            switched[0].1.subtitle,
            Some(SubtitleStart::Local(ref s)) if s.grant_id == sub.grant_id
        ));
    }

    // Reconnect carries audio_track & local SubtitleStart as well.
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::Failed,
        state: None,
        position_ms: None,
        tracks: None,
        film: None,
    })
    .await;
    let started = h.ports.m8b.started_with.lock().unwrap();
    assert_eq!(started.len(), 2);
    assert_eq!(started[1].1.audio_track.as_deref(), Some("a1"));
    assert!(matches!(
        started[1].1.subtitle,
        Some(SubtitleStart::Local(ref s)) if s.grant_id == sub.grant_id
    ));
}

#[tokio::test]
async fn fallback_keeps_a_failure_that_arrived_during_the_switch() {
    // (a) Failed(LinkExpired) arrives during switch_variant; fallback keeps Failed and reconnect runs once afterwards.
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the switch under test needs the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.m8b.gate_next_switch(Arc::clone(&gate));
    h.ports
        .m8b
        .fail_switch_variant
        .store(true, Ordering::Release);

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let switch_task = tokio::spawn(async move { svc.switch_variant(&key, &sid, "720p").await });
    with_timeout("switch entered", gate.entered()).await;

    let svc_ev = Arc::clone(&h.service);
    let key_ev = opened.key.clone();
    let reconnect_task = tokio::spawn(async move {
        svc_ev
            .on_media_event(PlaybackEvent {
                session: key_ev,
                kind: PlaybackEventKind::Failed,
                state: None,
                position_ms: None,
                tracks: None,
                film: None,
            })
            .await;
    });
    tokio::task::yield_now().await;
    assert_eq!(
        h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
        PlaybackPhase::Failed(PlaybackFailure::LinkExpired)
    );

    gate.finish();
    let res = with_timeout("switch", switch_task).await.unwrap().unwrap();
    assert!(res.fell_back);
    with_timeout("reconnect", reconnect_task).await.unwrap();
    let boot = h.service.bootstrap("viewer-1").unwrap();
    assert_eq!(boot.opened.key.generation, 2);
    assert_eq!(boot.opened.state.phase, PlaybackPhase::Playing);
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 3);

    // (b) Ended arrives during switch_variant; fallback keeps Ended.
    let h2 = Harness::new().await;
    h2.ports.m8b.set_variants(two_variants());
    let opened2 = h2.open("viewer-2", "v1").await.unwrap();
    // M8-R96 A: the switch under test runs after the first restart.
    h2.send_event(restart_state(
        &opened2.key,
        PlaybackPhase::Playing,
        opened2.state.duration_ms,
    ))
    .await;
    let gate2 = Latch::new();
    h2.ports.m8b.gate_next_switch(Arc::clone(&gate2));
    h2.ports
        .m8b
        .fail_switch_variant
        .store(true, Ordering::Release);

    let svc2 = Arc::clone(&h2.service);
    let key2 = opened2.key.clone();
    let sid2 = h2.session_id.clone();
    let switch_task2 = tokio::spawn(async move { svc2.switch_variant(&key2, &sid2, "720p").await });
    with_timeout("switch2 entered", gate2.entered()).await;
    h2.send_event(PlaybackEvent {
        session: opened2.key.clone(),
        kind: PlaybackEventKind::StateChanged,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Ended,
            position_ms: 60_000,
            duration_ms: 60_000,
            ..Default::default()
        }),
        position_ms: Some(60_000),
        tracks: None,
        film: None,
    })
    .await;
    gate2.finish();
    let res2 = with_timeout("switch2", switch_task2)
        .await
        .unwrap()
        .unwrap();
    assert!(res2.fell_back);
    assert_eq!(res2.opened.state.phase, PlaybackPhase::Ended);
}

#[tokio::test]
async fn success_replaces_a_failure_of_the_old_stream() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the switch under test needs the first restart.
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

    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(PlaybackFailure::MediaUnavailable),
            position_ms: 5_000,
            duration_ms: 60_000,
            ..Default::default()
        }),
        position_ms: Some(5_000),
        tracks: None,
        film: None,
    })
    .await;
    gate.finish();
    let res = with_timeout("switch", switch_task).await.unwrap().unwrap();
    assert!(!res.fell_back);
    assert_eq!(res.opened.state.phase, PlaybackPhase::Playing);
    assert_eq!(res.opened.state.variant_id.as_deref(), Some("720p"));
}
