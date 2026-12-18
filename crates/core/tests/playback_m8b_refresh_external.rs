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
    playback::{
        ExternalPlayer, PlaybackAction, PlaybackEvent, PlaybackEventKind, PlaybackFailure,
        PlaybackPhase, PlaybackState,
    },
};
use playback_common::{Harness, restart_state, with_timeout};

fn expired_event(key: &mypikpak_domain::playback::SessionKey) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
            position_ms: 8_000,
            duration_ms: 60_000,
            variant_id: Some("original".into()),
            ..Default::default()
        }),
        position_ms: Some(8_000),
        tracks: None,
        film: None,
    }
}

#[tokio::test]
async fn refresh_only_when_link_expired() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: after the first restart the session is `Playing`, so the
    // remaining `refresh_stream` rejection comes from the link state, not
    // the loading phase.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    assert_eq!(
        with_timeout(
            "refresh while playing",
            h.service.refresh_stream(&opened.key, &h.session_id),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    h.control(&opened.key, PlaybackAction::Pause).await.unwrap();
    assert_eq!(
        with_timeout(
            "refresh while paused",
            h.service.refresh_stream(&opened.key, &h.session_id),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn refresh_returns_new_key_and_old_key_is_stale() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.ports.fail_refresh.store(true, Ordering::Release);
    h.send_event(expired_event(&opened.key)).await;
    assert_eq!(
        h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
        PlaybackPhase::Failed(PlaybackFailure::LinkExpired)
    );

    h.ports.fail_refresh.store(false, Ordering::Release);
    let refreshed = with_timeout(
        "refresh_stream",
        h.service.refresh_stream(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert_eq!(refreshed.key.generation, 2);
    assert_eq!(refreshed.state.phase, PlaybackPhase::Playing);
    assert_eq!(
        h.control(&opened.key, PlaybackAction::Pause)
            .await
            .unwrap_err(),
        DomainError::StaleSession
    );
    assert_eq!(h.ports.release.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn auto_reconnect_runs_once_then_fails() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut rx = h.subscribe(&opened.key).await.unwrap();
    h.ports.fail_refresh.store(true, Ordering::Release);
    h.send_event(expired_event(&opened.key)).await;

    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 2);
    let e1 = with_timeout("failed", rx.recv()).await.unwrap();
    let e2 = with_timeout("reconnecting", rx.recv()).await.unwrap();
    let e3 = with_timeout("failed again", rx.recv()).await.unwrap();
    assert_eq!(e1.kind, PlaybackEventKind::Failed);
    assert_eq!(e2.state.unwrap().phase, PlaybackPhase::Reconnecting);
    assert_eq!(
        e3.state.unwrap().phase,
        PlaybackPhase::Failed(PlaybackFailure::LinkExpired)
    );
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn external_list_empty_without_port() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let list = with_timeout(
        "list external",
        h.service.list_external_players(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert!(list.is_empty());
}

#[tokio::test]
async fn external_launch_unknown_app_is_invalid_input() {
    let h = Harness::with_m8b_aux().await;
    h.ports.m8b.set_external_players(vec![ExternalPlayer {
        app_id: "mpv".into(),
        display_name: "mpv".into(),
    }]);
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let err = with_timeout(
        "launch unknown",
        h.service
            .launch_external_player(&opened.key, &h.session_id, "vlc"),
    )
    .await
    .unwrap_err();
    assert_eq!(err, DomainError::InvalidInput);
    assert_eq!(h.ports.m8b.launch_external_calls.load(Ordering::Relaxed), 0);

    with_timeout(
        "launch mpv",
        h.service
            .launch_external_player(&opened.key, &h.session_id, "mpv"),
    )
    .await
    .unwrap();
    assert_eq!(h.ports.m8b.launch_external_calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn grant_never_in_debug_dto_or_errors() {
    let h = Harness::with_m8b_aux().await;
    let grant = mypikpak_domain::playback::StreamGrant::new("super-secret-grant".into());
    let source = mypikpak_core::playback::SubtitleSource {
        grant_id: "sub-1".into(),
        file_name: "a.srt".into(),
        format: mypikpak_domain::playback::SubtitleFormat::Srt,
        text: "secret-subtitle-body".into(),
    };
    let start = mypikpak_core::playback::MediaStart {
        account: "secret-account".into(),
        grant: grant.clone(),
        variant_id: "original".into(),
        position_ms: 0,
        rate: mypikpak_domain::playback::PlaybackRate::R1_0,
        volume: 100,
        muted: false,
        paused: false,
        audio_track: None,
        subtitle: None,
    };
    assert!(!format!("{grant:?}").contains("super-secret-grant"));
    assert!(!format!("{start:?}").contains("super-secret-grant"));
    assert!(!format!("{source:?}").contains("secret-subtitle-body"));
    let opened = h.open("viewer-1", "v1").await.unwrap();
    assert!(!format!("{opened:?}").contains("synthetic-refresh"));
    let err = DomainError::SubtitleUnavailable;
    assert!(!format!("{err:?}").contains("secret"));
}
