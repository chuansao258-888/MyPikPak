mod playback_common;

use std::sync::{Arc, atomic::Ordering};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, MediaVariant, PlaybackAction, PlaybackPhase, PlaybackRate, PlaybackState,
        VariantLabel,
    },
};
use playback_common::{Harness, Latch, restart_state, with_timeout};

#[test]
fn rate_is_a_closed_set() {
    let expected = [
        (PlaybackRate::R0_5, 500),
        (PlaybackRate::R1_0, 1_000),
        (PlaybackRate::R1_25, 1_250),
        (PlaybackRate::R1_5, 1_500),
        (PlaybackRate::R2_0, 2_000),
        (PlaybackRate::R3_0, 3_000),
    ];
    assert_eq!(PlaybackRate::ALL.len(), expected.len());
    for (rate, millis) in expected {
        assert_eq!(rate.millis(), millis);
        let json = serde_json::to_string(&rate).expect("serialize rate");
        assert_eq!(serde_json::from_str::<PlaybackRate>(&json).unwrap(), rate);
    }
    for bad in ["\"1.75x\"", "\"r4_0\"", "1.5", "0", "\"r0_25\""] {
        assert!(serde_json::from_str::<PlaybackRate>(bad).is_err());
    }
}

#[test]
fn state_defaults_for_new_fields() {
    let state = PlaybackState::default();
    assert_eq!(state.rate, PlaybackRate::R1_0);
    assert_eq!(state.volume, 100);
    assert!(!state.muted);
    assert_eq!(state.audio_track, None);
    assert_eq!(state.subtitle_track, None);
    assert!(state.tracks.is_empty());
}

#[tokio::test]
async fn open_video_ignores_legacy_local_history() {
    let h = Harness::new().await;
    h.store.seed(
        "account-a",
        mypikpak_domain::playback::HistoryEntry {
            entry_id: EntryId("v1".into()),
            entry_name: "v1".into(),
            category: mypikpak_domain::playback::MediaCategory::Video,
            position_ms: 22_000,
            duration_ms: 60_000,
            status: mypikpak_domain::playback::HistoryStatus::Resumable,
            updated_at: 0,
        },
    );

    let opened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(
        opened.resume_from_ms, None,
        "HS-07: old local history is ignored"
    );
    assert_eq!(opened.state.position_ms, 0);
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);

    let started = h.ports.m8b.started_with.lock().unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].0, opened.key);
    assert_eq!(started[0].1.grant.expose(), "synthetic-refresh");
    assert_eq!(started[0].1.variant_id, "original");
    assert_eq!(started[0].1.position_ms, 0);
    assert_eq!(started[0].1.rate, PlaybackRate::R1_0);
    assert_eq!(started[0].1.volume, 100);
    assert!(!started[0].1.muted);
    assert!(!started[0].1.paused);
}

#[tokio::test]
async fn open_prefers_original_then_720_then_480() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(vec![
        MediaVariant {
            variant_id: "v-480".into(),
            label: VariantLabel::P480,
            selectable: true,
        },
        MediaVariant {
            variant_id: "v-720".into(),
            label: VariantLabel::P720,
            selectable: true,
        },
        MediaVariant {
            variant_id: "v-orig".into(),
            label: VariantLabel::Original,
            selectable: false,
        },
    ]);
    let opened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(opened.state.variant_id.as_deref(), Some("v-720"));

    h.ports.m8b.set_variants(vec![
        MediaVariant {
            variant_id: "v-480".into(),
            label: VariantLabel::P480,
            selectable: true,
        },
        MediaVariant {
            variant_id: "v-720".into(),
            label: VariantLabel::P720,
            selectable: false,
        },
    ]);
    let opened2 = h.open("viewer-2", "v2").await.unwrap();
    assert_eq!(opened2.state.variant_id.as_deref(), Some("v-480"));
}

#[tokio::test]
async fn open_without_selectable_variant_is_media_unavailable() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(vec![
        MediaVariant {
            variant_id: "v-orig".into(),
            label: VariantLabel::Original,
            selectable: false,
        },
        MediaVariant {
            variant_id: "v-720".into(),
            label: VariantLabel::P720,
            selectable: false,
        },
    ]);
    let err = h.open("viewer-1", "v1").await.unwrap_err();
    assert_eq!(err, DomainError::DriveNotFound);
    assert!(!h.service.has_window("viewer-1"));
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 0);
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn open_grant_failure_commits_nothing() {
    let h = Harness::new().await;
    let existing = h.open("viewer-1", "v1").await.unwrap();
    h.ports.fail_refresh.store(true, Ordering::Release);

    let err = h.open("viewer-1", "v2").await.unwrap_err();
    assert_eq!(err, DomainError::NetworkFailed);
    let boot = h.service.bootstrap("viewer-1").unwrap();
    assert_eq!(boot.opened.key, existing.key);
    assert_eq!(
        boot.opened.film.items[boot.opened.film.index as usize].entry_id,
        EntryId("v1".into())
    );
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 1);
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn step_keeps_rate_and_volume_and_reselects_variant() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    with_timeout(
        "set_rate",
        h.service
            .set_rate(&opened.key, &h.session_id, PlaybackRate::R1_5),
    )
    .await
    .unwrap();
    with_timeout(
        "set_volume",
        h.service.set_volume(&opened.key, &h.session_id, 42, true),
    )
    .await
    .unwrap();

    h.ports.m8b.set_variants(vec![MediaVariant {
        variant_id: "v2-720".into(),
        label: VariantLabel::P720,
        selectable: true,
    }]);
    let stepped = h
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .unwrap();
    assert_eq!(stepped.key.generation, 2);
    assert_eq!(stepped.state.rate, PlaybackRate::R1_5);
    assert_eq!(stepped.state.volume, 42);
    assert!(stepped.state.muted);
    assert_eq!(stepped.state.variant_id.as_deref(), Some("v2-720"));

    let started = h.ports.m8b.started_with.lock().unwrap();
    assert_eq!(started.len(), 2);
    assert_eq!(started[1].1.rate, PlaybackRate::R1_5);
    assert_eq!(started[1].1.volume, 42);
    assert!(started[1].1.muted);
    assert_eq!(started[1].1.variant_id, "v2-720");
}

#[tokio::test]
async fn seek_table() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: seek is blocked while `Loading`; report the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let cases = [
        (0, Ok(0)),
        (30_000, Ok(30_000)),
        (60_000, Ok(60_000)),
        (60_001, Err(DomainError::InvalidInput)),
    ];
    for (target, expected) in cases {
        let res = with_timeout("seek", h.service.seek(&opened.key, &h.session_id, target)).await;
        match expected {
            Ok(pos) => assert_eq!(res.unwrap().state.position_ms, pos),
            Err(err) => assert_eq!(res.unwrap_err(), err),
        }
    }

    h.ports.duration_ms.store(0, Ordering::Release);
    let unknown = h.open("viewer-2", "v2").await.unwrap();
    // M8-R96 A: the second fresh open is also `Loading` until its restart.
    h.send_event(restart_state(
        &unknown.key,
        PlaybackPhase::Playing,
        unknown.state.duration_ms,
    ))
    .await;
    assert_eq!(
        with_timeout("seek 0", h.service.seek(&unknown.key, &h.session_id, 0))
            .await
            .unwrap()
            .state
            .position_ms,
        0
    );
    assert_eq!(
        with_timeout("seek 1", h.service.seek(&unknown.key, &h.session_id, 1))
            .await
            .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(h.ports.m8b.seek_calls.load(Ordering::Relaxed), 4);
}

#[tokio::test]
async fn seek_is_serialized_without_writing_legacy_history() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: report the first restart so the seek reaches the controller.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.m8b.gate_next_seek(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key1 = opened.key.clone();
    let sid1 = h.session_id.clone();
    let t1 = tokio::spawn(async move { svc.seek(&key1, &sid1, 15_000).await });

    with_timeout("seek entered", gate.entered()).await;
    let svc2 = Arc::clone(&h.service);
    let key2 = opened.key.clone();
    let sid2 = h.session_id.clone();
    let t2 = tokio::spawn(async move { svc2.seek(&key2, &sid2, 25_000).await });
    tokio::task::yield_now().await;
    assert_eq!(h.ports.m8b.seek_calls.load(Ordering::Relaxed), 1);

    gate.finish();
    with_timeout("t1", t1).await.unwrap().unwrap();
    let second = with_timeout("t2", t2).await.unwrap().unwrap();
    assert_eq!(second.state.position_ms, 25_000);
    assert_eq!(h.ports.m8b.seek_calls.load(Ordering::Relaxed), 2);
    // HS-02 reporting is covered by the server-history tests; this test only
    // verifies seek serialization and controller state.
}

#[tokio::test]
async fn seek_after_ended_pauses() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut state = opened.state.clone();
    state.phase = PlaybackPhase::Ended;
    h.send_event(mypikpak_domain::playback::PlaybackEvent {
        session: opened.key.clone(),
        kind: mypikpak_domain::playback::PlaybackEventKind::StateChanged,
        state: Some(state),
        position_ms: Some(60_000),
        tracks: None,
        film: None,
    })
    .await;

    let sought = with_timeout(
        "seek after ended",
        h.service.seek(&opened.key, &h.session_id, 10_000),
    )
    .await
    .unwrap();
    assert_eq!(sought.state.phase, PlaybackPhase::Paused);
    assert_eq!(sought.state.position_ms, 10_000);
}

#[tokio::test]
async fn set_rate_and_volume_reach_the_controller() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let rated = with_timeout(
        "set_rate",
        h.service
            .set_rate(&opened.key, &h.session_id, PlaybackRate::R2_0),
    )
    .await
    .unwrap();
    assert_eq!(rated.state.rate, PlaybackRate::R2_0);

    let vol = with_timeout(
        "set_volume",
        h.service.set_volume(&opened.key, &h.session_id, 75, true),
    )
    .await
    .unwrap();
    assert_eq!(vol.state.volume, 75);
    assert!(vol.state.muted);
    assert_eq!(
        *h.ports.m8b.rates.lock().unwrap(),
        vec![(opened.key.clone(), PlaybackRate::R2_0)]
    );
    assert_eq!(
        *h.ports.m8b.volumes.lock().unwrap(),
        vec![(opened.key, 75, true)]
    );
}

#[tokio::test]
async fn volume_out_of_range_is_invalid_input() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let err = with_timeout(
        "set_volume 101",
        h.service.set_volume(&opened.key, &h.session_id, 101, false),
    )
    .await
    .unwrap_err();
    assert_eq!(err, DomainError::InvalidInput);
    assert_eq!(h.ports.m8b.set_volume_calls.load(Ordering::Relaxed), 0);
}
