#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! `media.subtitle.fetch` and `media.stream.refresh` core behavior.

mod playback_common;

use std::sync::atomic::Ordering;

use mypikpak_core::playback::{STREAM_REFRESH_OPERATION, SUBTITLE_FETCH_OPERATION};
use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackAction, SubtitleFormat},
};
use playback_common::{Harness, Latch, server_match, with_timeout};

#[tokio::test]
async fn disabled_subtitle_operation_reaches_no_port() {
    let h = Harness::omitting(&[SUBTITLE_FETCH_OPERATION]).await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let listed = with_timeout(
        "list",
        h.service.list_server_subtitles(&opened.key, &h.session_id),
    )
    .await;
    assert_eq!(listed.unwrap_err(), DomainError::UnsupportedCapability);
    let loaded = with_timeout(
        "load",
        h.service
            .load_server_subtitle(&opened.key, &h.session_id, "match-1"),
    )
    .await;
    assert_eq!(loaded.unwrap_err(), DomainError::UnsupportedCapability);
    assert!(h.ports.subtitles.queries.lock().unwrap().is_empty());
    assert!(h.ports.subtitles.fetched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn disabled_refresh_keeps_open_working_and_blocks_manual_refresh() {
    let h = Harness::omitting(&[STREAM_REFRESH_OPERATION]).await;
    // Open still issues its grant under `media.stream.resolve`.
    let opened = h.open("viewer-1", "v1").await.unwrap();
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);
    let result = with_timeout(
        "refresh_stream",
        h.service.refresh_stream(&opened.key, &h.session_id),
    )
    .await;
    assert_eq!(result.unwrap_err(), DomainError::UnsupportedCapability);
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn empty_match_list_is_a_normal_result() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let listed = with_timeout(
        "list",
        h.service.list_server_subtitles(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert!(listed.is_empty());
    let entry_name = opened.film.items[opened.film.index as usize]
        .entry_name
        .clone();
    assert_eq!(
        *h.ports.subtitles.queries.lock().unwrap(),
        vec![("gcid-v1".to_owned(), entry_name, 60_000)]
    );
}

#[tokio::test]
async fn query_failure_is_not_reported_as_empty() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    *h.ports.subtitles.query_error.lock().unwrap() = Some(DomainError::NetworkFailed);
    let listed = with_timeout(
        "list",
        h.service.list_server_subtitles(&opened.key, &h.session_id),
    )
    .await;
    assert_eq!(listed.unwrap_err(), DomainError::NetworkFailed);
}

#[tokio::test]
async fn listed_match_is_filtered_by_extension_and_loads_as_a_grant() {
    let h = Harness::with_m8b_aux().await;
    *h.ports.subtitles.matches.lock().unwrap() = vec![
        server_match("movie.zh", "ASS"),
        server_match("image-subs", "sup"),
        server_match("movie.srt", "srt"),
    ];
    *h.ports.subtitles.fetch_bytes.lock().unwrap() = b"[Events]\n".to_vec();
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let listed = with_timeout(
        "list",
        h.service.list_server_subtitles(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    let names: Vec<_> = listed.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["movie.zh", "movie.srt"]);

    let loaded = with_timeout(
        "load",
        h.service
            .load_server_subtitle(&opened.key, &h.session_id, &listed[0].match_id),
    )
    .await
    .unwrap();
    assert_eq!(loaded.file_name, "movie.zh.ass");
    assert_eq!(loaded.format, SubtitleFormat::Ass);
    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert_eq!(state.subtitle_track, Some(loaded.grant_id));
    assert_eq!(h.ports.m8b.load_subtitle_calls.load(Ordering::Relaxed), 1);

    // A name that already carries its extension is not suffixed again.
    let second = with_timeout(
        "load second",
        h.service
            .load_server_subtitle(&opened.key, &h.session_id, &listed[1].match_id),
    )
    .await
    .unwrap();
    assert_eq!(second.file_name, "movie.srt");
}

#[tokio::test]
async fn unknown_match_and_unreadable_bytes_load_nothing() {
    let h = Harness::with_m8b_aux().await;
    *h.ports.subtitles.matches.lock().unwrap() = vec![server_match("movie", "srt")];
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let unknown = with_timeout(
        "unknown",
        h.service
            .load_server_subtitle(&opened.key, &h.session_id, "match-404"),
    )
    .await;
    assert_eq!(unknown.unwrap_err(), DomainError::InvalidInput);
    assert!(h.ports.subtitles.fetched.lock().unwrap().is_empty());

    let listed = with_timeout(
        "list",
        h.service.list_server_subtitles(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    let empty_bytes = with_timeout(
        "load empty",
        h.service
            .load_server_subtitle(&opened.key, &h.session_id, &listed[0].match_id),
    )
    .await;
    assert_eq!(empty_bytes.unwrap_err(), DomainError::SubtitleUnavailable);
    assert_eq!(h.ports.m8b.load_subtitle_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn matches_do_not_survive_a_step_and_late_answers_are_stale() {
    let h = Harness::with_m8b_aux().await;
    *h.ports.subtitles.matches.lock().unwrap() = vec![server_match("movie", "srt")];
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let listed = with_timeout(
        "list",
        h.service.list_server_subtitles(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    let stepped = h
        .control(&opened.key, PlaybackAction::StepNext)
        .await
        .unwrap();
    let old_match = with_timeout(
        "load old match",
        h.service
            .load_server_subtitle(&stepped.key, &h.session_id, &listed[0].match_id),
    )
    .await;
    assert_eq!(old_match.unwrap_err(), DomainError::InvalidInput);

    // A query in flight does not block commands; its answer arrives stale.
    let gate = Latch::new();
    *h.ports.subtitles.query_gate.lock().unwrap() = Some(gate.clone());
    let service = h.service.clone();
    let (key, session) = (stepped.key.clone(), h.session_id.clone());
    let pending = tokio::spawn(async move { service.list_server_subtitles(&key, &session).await });
    with_timeout("query entered", gate.entered()).await;
    h.control(&stepped.key, PlaybackAction::StepNext)
        .await
        .unwrap();
    gate.finish();
    let late = with_timeout("late list", pending).await.unwrap();
    assert_eq!(late.unwrap_err(), DomainError::StaleSession);
}
