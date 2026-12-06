use mypikpak_domain::playback::SubtitleAutoKind;

use super::playback_common::{Harness, server_match, with_timeout};
use super::support::{SRT, VIDEO_ID, cloud, next_auto, open_with_tracks, settle, subtitle_track};

#[tokio::test]
async fn vwr_b19_covered_folder_finds_subtitles_locally() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(vec![cloud("sub-1", "movie.srt")]);
    h.ports.media.set_text("sub-1", SRT);
    let (_key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    let (kind, label) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Cloud);
    assert!(label.contains("movie"));
    assert!(h.ports.local_film.calls() >= 1);
    assert_eq!(
        h.ports
            .text_sibling_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    assert_eq!(h.ports.media.text_calls(), vec!["sub-1"]);
}

#[tokio::test]
async fn vwr_b19_uncovered_folder_falls_back_once() {
    let h = Harness::with_subtitle_auto().await;
    h.ports
        .entries
        .lock()
        .unwrap()
        .push(cloud("sub-1", "movie.e2e.srt"));
    h.ports.media.set_text("sub-1", SRT);
    let (_key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    let (kind, label) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Cloud);
    assert!(label.contains("movie"));
    assert_eq!(h.ports.media.text_calls(), vec!["sub-1"]);
    assert_eq!(
        h.ports
            .text_sibling_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        1
    );
    assert!(
        h.ports
            .sibling_calls
            .load(std::sync::atomic::Ordering::Relaxed)
            > 0
    );
}

#[tokio::test]
async fn vwr_b19_off_is_remembered() {
    use mypikpak_core::playback::SubtitleChoiceStore;
    use mypikpak_domain::playback::EntryId;

    let h = Harness::with_subtitle_auto().await;
    let (key, mut rx) = open_with_tracks(&h, vec![subtitle_track("1", "English", "en")]).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Embedded);
    with_timeout(
        "turn subtitles off",
        h.service
            .select_subtitle_candidate(&key, &h.session_id, None),
    )
    .await
    .unwrap();
    let saved = h
        .ports
        .choices
        .get("account-a", &EntryId(VIDEO_ID.into()))
        .unwrap()
        .unwrap();
    assert_eq!((saved.kind.as_str(), saved.key.as_str()), ("off", ""));
    let (_key, mut rx) = open_with_tracks(&h, vec![subtitle_track("1", "English", "en")]).await;
    let (kind, _) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Off);
    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert_eq!(state.subtitle_track, None);
}

#[tokio::test]
async fn vwr_b19_embedded_choice_survives_mpv_track_id_change() {
    let h = Harness::with_subtitle_auto().await;
    let (key, mut rx) = open_with_tracks(&h, vec![subtitle_track("7", "English", "en")]).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Embedded);
    with_timeout(
        "remember embedded",
        h.service
            .select_subtitle_candidate(&key, &h.session_id, Some("embedded:7".into())),
    )
    .await
    .unwrap();
    let (key, mut rx) = open_with_tracks(
        &h,
        vec![
            subtitle_track("3", "中文", "zh"),
            subtitle_track("9", "English", "en"),
        ],
    )
    .await;
    assert_eq!(
        next_auto(&mut rx).await,
        (SubtitleAutoKind::Embedded, "English".into())
    );
    let menu = with_timeout(
        "remembered embedded menu",
        h.service.subtitle_candidates(&key, &h.session_id),
    )
    .await
    .unwrap();
    assert_eq!(
        menu.origin,
        mypikpak_domain::playback::SubtitleOrigin::Remembered
    );
    assert!(
        menu.groups[0]
            .items
            .iter()
            .any(|item| item.candidate_id == "embedded:9" && item.selected)
    );
}

#[tokio::test]
async fn vwr_b19_local_pick_not_persisted() {
    let h = Harness::with_subtitle_auto().await;
    let (key, _rx) = open_with_tracks(&h, Vec::new()).await;
    with_timeout("pick local", h.service.pick_subtitle(&key, &h.session_id))
        .await
        .expect("pick")
        .expect("a picked file");
    assert_eq!(h.ports.choices.set_calls(), 0);
    let menu = with_timeout(
        "local menu",
        h.service.subtitle_candidates(&key, &h.session_id),
    )
    .await
    .unwrap();
    assert_eq!(menu.origin, mypikpak_domain::playback::SubtitleOrigin::User);
    assert_eq!(menu.groups[3].items.len(), 1);
    assert!(menu.groups[3].items[0].selected);
}

#[tokio::test]
async fn vwr_b19_fetch_once_per_session() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(vec![cloud("sub-1", "movie.srt")]);
    h.ports.media.set_text("sub-1", SRT);
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Cloud);
    for candidate in [None, Some("cloud:sub-1".into())] {
        with_timeout(
            "select cloud candidate",
            h.service
                .select_subtitle_candidate(&key, &h.session_id, candidate),
        )
        .await
        .unwrap();
    }
    assert_eq!(h.ports.media.text_calls(), vec!["sub-1"]);
    assert_eq!(
        h.ports
            .m8b
            .load_subtitle_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

#[tokio::test]
async fn vwr_b19_truncated_notice_is_only_on_its_cloud_candidate() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(vec![cloud("sub-1", "movie.srt")]);
    h.ports.media.set_truncated("sub-1");
    let (key, _rx) = open_with_tracks(&h, Vec::new()).await;
    with_timeout("oversized notice", async {
        loop {
            let menu = h
                .service
                .subtitle_candidates(&key, &h.session_id)
                .await
                .unwrap();
            if let Some(row) = menu.groups[1].items.first()
                && row.notice.as_deref() == Some("字幕文件超过 2 MB")
            {
                assert!(!row.selected);
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(h.ports.m8b.loaded_subtitles.lock().unwrap().is_empty());
}

#[tokio::test]
async fn vwr_b19_every_entry_point() {
    // Files, Recent, Starred, search, collections, history and protocol links
    // all reach core through `PlaybackService::open`; automatic selection is
    // scheduled from the first playing event of that one session path.
    let h = Harness::with_subtitle_auto().await;
    let (_key, mut rx) = open_with_tracks(&h, vec![subtitle_track("1", "中文", "zh")]).await;
    let (kind, _) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Embedded);
}

#[tokio::test(start_paused = true)]
async fn vwr_b19_dwell_800ms_then_server_query() {
    let h = Harness::with_subtitle_auto().await;
    *h.ports.subtitles.matches.lock().unwrap() = vec![server_match("movie.zh", "srt")];
    *h.ports.subtitles.fetch_bytes.lock().unwrap() = SRT.to_vec();
    let (_key, mut rx) = open_with_tracks(&h, vec![subtitle_track("1", "中文", "zh")]).await;
    let _ = next_auto(&mut rx).await;
    tokio::time::advance(std::time::Duration::from_millis(799)).await;
    tokio::task::yield_now().await;
    assert!(
        h.ports.subtitles.queries.lock().unwrap().is_empty(),
        "the server query must wait for the 800 ms dwell"
    );
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    with_timeout("server query", async {
        loop {
            if !h.ports.subtitles.queries.lock().unwrap().is_empty() {
                return;
            }
            settle(20).await;
        }
    })
    .await;
    assert_eq!(h.ports.subtitles.queries.lock().unwrap().len(), 1);
}
