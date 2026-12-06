use mypikpak_domain::playback::{PlaybackAction, SessionKey, SubtitleAutoKind};

use super::playback_common::{Harness, Latch, server_match, with_timeout};
use super::support::{SRT, cloud, next_auto, open_with_tracks, settle, subtitle_track};

#[tokio::test]
async fn vwr_b19_server_result_never_overrides_user_choice() {
    let h = Harness::with_subtitle_auto().await;
    *h.ports.subtitles.matches.lock().unwrap() = vec![server_match("movie.zh", "srt")];
    *h.ports.subtitles.fetch_bytes.lock().unwrap() = SRT.to_vec();
    h.ports
        .local_film
        .cover(vec![cloud("fallback", "movie.eng.srt")]);
    h.ports.media.set_text("fallback", SRT);
    let (key, mut rx) = open_with_tracks(
        &h,
        vec![
            subtitle_track("1", "中文", "zh"),
            subtitle_track("2", "English", "en"),
        ],
    )
    .await;
    let (kind, _) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Embedded);
    with_timeout(
        "user pick a cloud fallback",
        h.service
            .select_subtitle_candidate(&key, &h.session_id, Some("cloud:fallback".into())),
    )
    .await
    .expect("user pick");
    let picked_track = h
        .service
        .bootstrap("viewer-1")
        .unwrap()
        .opened
        .state
        .subtitle_track
        .unwrap();
    settle(1_100).await;
    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert_eq!(state.subtitle_track.as_deref(), Some(picked_track.as_str()));
    assert_eq!(
        h.ports.m8b.loaded_subtitles.lock().unwrap()[0].1.file_name,
        "movie.eng.srt"
    );
    assert_eq!(h.ports.subtitles.queries.lock().unwrap().len(), 1);
    assert!(
        !h.ports
            .subtitles
            .fetched
            .lock()
            .unwrap()
            .iter()
            .any(|n| n == "movie.zh")
    );
}

#[tokio::test]
async fn vwr_b19_user_pick_during_server_arrival_wins() {
    let h = Harness::with_subtitle_auto().await;
    let gate = Latch::new();
    *h.ports.subtitles.query_gate.lock().unwrap() = Some(gate.clone());
    *h.ports.subtitles.matches.lock().unwrap() = vec![server_match("movie.zh", "srt")];
    *h.ports.subtitles.fetch_bytes.lock().unwrap() = SRT.to_vec();
    let (key, _rx) = open_with_tracks(&h, Vec::new()).await;
    with_timeout("server query entered", gate.entered()).await;
    let picked = h
        .service
        .pick_subtitle(&key, &h.session_id)
        .await
        .expect("pick")
        .expect("a picked file");
    gate.finish();
    settle(200).await;
    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert_eq!(state.subtitle_track, Some(picked.grant_id));
}

#[tokio::test(start_paused = true)]
async fn vwr_b19_same_step_never_flips() {
    let h = Harness::with_subtitle_auto().await;
    h.ports
        .local_film
        .cover(vec![cloud("tagged", "movie.chs.srt")]);
    h.ports.media.set_text("tagged", SRT);
    *h.ports.subtitles.matches.lock().unwrap() = vec![server_match("movie.zh", "srt")];
    *h.ports.subtitles.fetch_bytes.lock().unwrap() = SRT.to_vec();
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Cloud);
    tokio::time::advance(std::time::Duration::from_millis(800)).await;
    with_timeout("server appears without replacing cloud", async {
        loop {
            let menu = h
                .service
                .subtitle_candidates(&key, &h.session_id)
                .await
                .unwrap();
            if !menu.groups[2].items.is_empty() {
                assert!(menu.groups[1].items[0].selected);
                assert!(!menu.groups[2].items[0].selected);
                break;
            }
            settle(1).await;
        }
    })
    .await;
    assert!(h.ports.subtitles.fetched.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn vwr_b19_rapid_step_bounded_calls() {
    use super::support::{movie_entry, playing};
    use mypikpak_domain::playback::EntryId;

    let h = Harness::with_subtitle_auto().await;
    let videos: Vec<_> = (0..=10)
        .map(|index| {
            let mut video = movie_entry();
            video.entry_id = EntryId(format!("rapid-{index}"));
            video.entry_name = format!("rapid-{index}.mkv");
            video
        })
        .collect();
    h.ports
        .entries
        .lock()
        .unwrap()
        .extend(videos.iter().cloned());
    let subtitles = (0..=10)
        .map(|index| {
            let id = format!("rapid-sub-{index}");
            h.ports.media.set_text(&id, SRT);
            cloud(&id, &format!("rapid-{index}.srt"))
        })
        .collect();
    h.ports.local_film.cover(subtitles);
    h.ports.local_film.cover_video(videos.clone());
    let mut key = h.open("viewer-1", "rapid-0").await.unwrap().key;
    for next in videos.iter().skip(1) {
        let gate = Latch::new();
        *h.ports.media.text_gate.lock().unwrap() = Some(gate.clone());
        h.send_event(playing(&key, Vec::new())).await;
        with_timeout("cloud read entered", gate.entered()).await;
        let old_generation = key.generation;
        key = h
            .control(&key, PlaybackAction::Select(next.entry_id.clone()))
            .await
            .expect("step")
            .key;
        assert_eq!(key.generation, old_generation + 1);
        gate.finish();
    }
    assert!(
        h.ports.subtitles.queries.lock().unwrap().is_empty(),
        "rapid steps must not issue server subtitle queries"
    );
    assert_eq!(
        h.ports.media.text_calls(),
        (0..10)
            .map(|i| format!("rapid-sub-{i}"))
            .collect::<Vec<_>>()
    );
    assert!(
        h.ports.m8b.loaded_subtitles.lock().unwrap().is_empty(),
        "rapid steps must abort same-folder reads before attach"
    );
}

#[tokio::test]
async fn vwr_b19_stale_fetch_never_attaches() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(vec![cloud("sub-1", "movie.srt")]);
    h.ports.media.set_text("sub-1", SRT);
    let gate = Latch::new();
    *h.ports.media.text_gate.lock().unwrap() = Some(gate.clone());
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    with_timeout("cloud fetch entered", gate.entered()).await;
    let switched: SessionKey = h
        .control(&key, PlaybackAction::StepNext)
        .await
        .expect("step")
        .key;
    assert_ne!(switched.generation, key.generation);
    gate.finish();
    settle(200).await;
    while let Ok(event) = rx.try_recv() {
        assert!(
            !matches!(
                event.kind,
                mypikpak_domain::playback::PlaybackEventKind::SubtitleAutoSelected {
                    kind: SubtitleAutoKind::Cloud,
                    ..
                }
            ),
            "a fetch aborted by a switch must never attach"
        );
    }
    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert!(
        state
            .subtitle_track
            .as_deref()
            .is_none_or(|id| !id.starts_with("auto-"))
    );
}
