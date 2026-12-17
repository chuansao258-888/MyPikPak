#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use std::sync::atomic::Ordering;

use mypikpak_core::playback::PickedSubtitle;
use mypikpak_domain::{
    error::DomainError,
    playback::{
        MediaTrack, MediaVariant, PlaybackEvent, PlaybackEventKind, PlaybackPhase, SubtitleFormat,
        TrackKind, VariantLabel,
    },
};
use playback_common::{Harness, restart_state, with_timeout};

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
        MediaVariant {
            variant_id: "480p".into(),
            label: VariantLabel::P480,
            selectable: false,
        },
    ]
}

#[tokio::test]
async fn switch_variant_success_keeps_generation_and_position() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: seek/switch run after the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    with_timeout("seek", h.service.seek(&opened.key, &h.session_id, 12_345))
        .await
        .unwrap();

    let switched = with_timeout(
        "switch_variant",
        h.service.switch_variant(&opened.key, &h.session_id, "720p"),
    )
    .await
    .unwrap();
    assert!(!switched.fell_back);
    assert_eq!(switched.to_variant_id, "720p");
    assert_eq!(switched.opened.key, opened.key);
    assert_eq!(switched.opened.state.position_ms, 12_345);
    assert_eq!(switched.opened.state.variant_id.as_deref(), Some("720p"));
    assert_eq!(switched.opened.state.phase, PlaybackPhase::Playing);
    assert_eq!(h.ports.m8b.switch_variant_calls.load(Ordering::Relaxed), 1);
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn switch_variant_failure_reports_fallback_and_keeps_old_stream() {
    for grant_failure in [true, false] {
        let h = Harness::new().await;
        h.ports.m8b.set_variants(two_variants());
        let opened = h.open("viewer-1", "v1").await.unwrap();
        // M8-R96 A: the switch under test runs after the first restart.
        h.send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
        with_timeout("seek", h.service.seek(&opened.key, &h.session_id, 9_000))
            .await
            .unwrap();
        if grant_failure {
            h.ports.fail_refresh.store(true, Ordering::Release);
        } else {
            h.ports
                .m8b
                .fail_switch_variant
                .store(true, Ordering::Release);
        }

        let res = with_timeout(
            "switch_variant fail",
            h.service.switch_variant(&opened.key, &h.session_id, "720p"),
        )
        .await
        .unwrap();
        assert!(res.fell_back);
        assert_eq!(res.to_variant_id, "original");
        assert_eq!(res.opened.key, opened.key);
        assert_eq!(res.opened.state.variant_id.as_deref(), Some("original"));
        assert_eq!(res.opened.state.position_ms, 9_000);
        assert_eq!(res.opened.state.phase, PlaybackPhase::Playing);
        assert_eq!(h.ports.release.load(Ordering::Relaxed), 0);
    }
}

#[tokio::test]
async fn switch_variant_unselectable_or_unknown_is_invalid_input() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();

    for bad in ["480p", "unknown", ""] {
        let err = with_timeout(
            "bad switch",
            h.service.switch_variant(&opened.key, &h.session_id, bad),
        )
        .await
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidInput);
    }
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);
    assert_eq!(h.ports.m8b.switch_variant_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn switch_variant_never_retries() {
    let h = Harness::new().await;
    h.ports.m8b.set_variants(two_variants());
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the switches under test run after the first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    h.ports
        .m8b
        .fail_switch_variant
        .store(true, Ordering::Release);

    let res = with_timeout(
        "switch fail once",
        h.service.switch_variant(&opened.key, &h.session_id, "720p"),
    )
    .await
    .unwrap();
    assert!(res.fell_back);
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 2);
    assert_eq!(h.ports.m8b.switch_variant_calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn tracks_changed_updates_state() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut rx = h.subscribe(&opened.key).await.unwrap();
    let tracks = vec![
        MediaTrack {
            track_id: "a1".into(),
            kind: TrackKind::Audio,
            label: "English".into(),
            language: Some("en".into()),
            embedded: true,
            ff_index: Some(1),
            forced: false,
        },
        MediaTrack {
            track_id: "s1".into(),
            kind: TrackKind::Subtitle,
            label: "Chinese".into(),
            language: Some("zh".into()),
            embedded: true,
            ff_index: Some(1),
            forced: false,
        },
    ];
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::TracksChanged,
        state: None,
        position_ms: None,
        tracks: Some(tracks.clone()),
        film: None,
    })
    .await;

    let delivered = with_timeout("tracks event", rx.recv()).await.unwrap();
    assert_eq!(delivered.kind, PlaybackEventKind::TracksChanged);
    assert_eq!(delivered.state.unwrap().tracks, tracks);
    assert_eq!(
        h.service.bootstrap("viewer-1").unwrap().opened.state.tracks,
        tracks
    );
}

#[tokio::test]
async fn select_track_table() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::TracksChanged,
        state: None,
        position_ms: None,
        tracks: Some(vec![
            MediaTrack {
                track_id: "a1".into(),
                kind: TrackKind::Audio,
                label: "Audio 1".into(),
                language: None,
                embedded: true,
                ff_index: Some(1),
                forced: false,
            },
            MediaTrack {
                track_id: "s1".into(),
                kind: TrackKind::Subtitle,
                label: "Sub 1".into(),
                language: None,
                embedded: true,
                ff_index: Some(1),
                forced: false,
            },
        ]),
        film: None,
    })
    .await;

    let ok_audio = with_timeout(
        "select a1",
        h.service.select_track(
            &opened.key,
            &h.session_id,
            TrackKind::Audio,
            Some("a1".into()),
        ),
    )
    .await
    .unwrap();
    assert_eq!(ok_audio.state.audio_track.as_deref(), Some("a1"));

    let ok_sub = with_timeout(
        "select s1",
        h.service.select_track(
            &opened.key,
            &h.session_id,
            TrackKind::Subtitle,
            Some("s1".into()),
        ),
    )
    .await
    .unwrap();
    assert_eq!(ok_sub.state.subtitle_track.as_deref(), Some("s1"));

    let disabled_sub = with_timeout(
        "disable sub",
        h.service
            .select_track(&opened.key, &h.session_id, TrackKind::Subtitle, None),
    )
    .await
    .unwrap();
    assert_eq!(disabled_sub.state.subtitle_track, None);

    assert_eq!(
        with_timeout(
            "wrong kind",
            h.service.select_track(
                &opened.key,
                &h.session_id,
                TrackKind::Audio,
                Some("s1".into()),
            ),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
}

#[tokio::test]
async fn pick_result_rules() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();

    // Valid .vtt with UTF-16 LE BOM
    let mut utf16le = vec![0xFF, 0xFE];
    for unit in "WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n".encode_utf16() {
        utf16le.extend_from_slice(&unit.to_le_bytes());
    }
    h.ports.m8b.set_picked_subtitle(Ok(Some(PickedSubtitle {
        file_name: "CAP.VTT".into(),
        bytes: utf16le,
    })));
    let info = with_timeout(
        "pick vtt",
        h.service.pick_subtitle(&opened.key, &h.session_id),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(info.format, SubtitleFormat::Vtt);

    let bad_cases = [
        PickedSubtitle {
            file_name: "bad.ass".into(),
            bytes: b"Dialogue: 0".to_vec(),
        },
        PickedSubtitle {
            file_name: "empty.srt".into(),
            bytes: Vec::new(),
        },
        PickedSubtitle {
            file_name: "huge.srt".into(),
            bytes: vec![b'a'; 4 * 1024 * 1024 + 1],
        },
        PickedSubtitle {
            file_name: "bad_utf8.srt".into(),
            bytes: vec![0xFF, 0x00, 0x80],
        },
    ];
    for picked in bad_cases {
        h.ports.m8b.set_picked_subtitle(Ok(Some(picked)));
        let err = with_timeout(
            "bad pick",
            h.service.pick_subtitle(&opened.key, &h.session_id),
        )
        .await
        .unwrap_err();
        assert_eq!(err, DomainError::SubtitleUnavailable);
    }
}

#[tokio::test]
async fn subtitle_failure_keeps_old_subtitle_and_video() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let first = with_timeout(
        "pick 1",
        h.service.pick_subtitle(&opened.key, &h.session_id),
    )
    .await
    .unwrap()
    .unwrap();
    h.ports
        .m8b
        .fail_load_subtitle
        .store(true, Ordering::Release);

    let err = with_timeout(
        "pick 2 fail",
        h.service.pick_subtitle(&opened.key, &h.session_id),
    )
    .await
    .unwrap_err();
    assert_eq!(err, DomainError::SubtitleUnavailable);
    let boot = h.service.bootstrap("viewer-1").unwrap();
    assert_eq!(boot.opened.key, opened.key);
    assert_eq!(
        boot.opened.state.subtitle_track.as_deref(),
        Some(first.grant_id.as_str())
    );
    assert_eq!(h.ports.start.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn subtitle_grants_bound_to_session_and_window() {
    let h = Harness::with_m8b_aux().await;
    let a = h.open("viewer-a", "v1").await.unwrap();
    let b = h.open("viewer-b", "v2").await.unwrap();

    let mut first_grant = String::new();
    for i in 0..17 {
        let info = with_timeout("pick", h.service.pick_subtitle(&a.key, &h.session_id))
            .await
            .unwrap()
            .unwrap();
        if i == 0 {
            first_grant = info.grant_id;
        }
    }
    assert_eq!(h.service.subtitle_grant_count("viewer-a"), 16);
    assert_eq!(
        with_timeout(
            "select evicted grant",
            h.service.select_track(
                &a.key,
                &h.session_id,
                TrackKind::Subtitle,
                Some(first_grant.clone()),
            ),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    let grant_a = with_timeout("pick a", h.service.pick_subtitle(&a.key, &h.session_id))
        .await
        .unwrap()
        .unwrap()
        .grant_id;
    assert_eq!(
        with_timeout(
            "cross window grant",
            h.service
                .select_track(&b.key, &h.session_id, TrackKind::Subtitle, Some(grant_a),),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );

    h.close(&a.key).await.unwrap();
    assert_eq!(h.service.subtitle_grant_count("viewer-a"), 0);
}
