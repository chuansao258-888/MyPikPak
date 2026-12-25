use std::time::{Duration, Instant};

#[path = "../support/budget.rs"]
mod budget_support;

use budget_support::budget;
use mypikpak_core::playback::SubtitleChoiceStore;
use mypikpak_core::playback::subtitle_auto::pair_cloud_candidates;
use mypikpak_domain::playback::{EntryId, MediaCategory, MediaEntryRef};

use super::playback_common::{ChoiceRecorder, Harness, with_timeout};
use super::support::{SRT, VIDEO_ID, add_movie, cloud, next_auto, playing, subtitle_track};

fn media_entry(id: &str, name: &str) -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(id.into()),
        entry_name: name.into(),
        category: MediaCategory::Text,
        parent_id: Some(EntryId("root".into())),
        size_bytes: None,
        modified_at: None,
    }
}

#[test]
fn vwr_b19_local_gather_5000_under_5ms() {
    let items: Vec<MediaEntryRef> = (0..5_000)
        .map(|index| media_entry(&format!("s{index}"), "movie.chs.srt"))
        .collect();
    let mut best = Duration::from_secs(60);
    let mut found = 0;
    // The cost of the code is its best time: other tests run beside this one.
    for _ in 0..20 {
        let start = Instant::now();
        found = pair_cloud_candidates("movie.mkv", &items).len();
        best = best.min(start.elapsed());
    }
    eprintln!(
        "vwr_b19_local_gather_5000 best={best:?} budget={:?}",
        budget(Duration::from_millis(5))
    );
    assert_eq!(found, 5_000);
    assert!(
        best < budget(Duration::from_millis(5)),
        "local gather took {best:?}"
    );
}

#[test]
fn vwr_b19_remembered_read_under_2ms() {
    let choices = ChoiceRecorder::default();
    choices.set_choice("account-a", "v1", "cloud", "sub-1");
    let entry = EntryId("v1".into());
    let start = Instant::now();
    let found = choices.get("account-a", &entry).unwrap();
    let elapsed = start.elapsed();
    eprintln!("vwr_b19_remembered_read={elapsed:?}");
    assert!(found.is_some());
    assert!(elapsed < budget(Duration::from_millis(2)));
}

#[tokio::test]
async fn vwr_b19_subtitle_visible_within_800ms() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(vec![cloud("sub-1", "movie.srt")]);
    h.ports.media.set_text("sub-1", SRT);
    add_movie(&h);
    let opened = h.open("viewer-1", VIDEO_ID).await.expect("open");
    let key = opened.key.clone();
    let mut rx = h.subscribe(&key).await.expect("subscribe");
    let start = Instant::now();
    h.send_event(playing(&key, Vec::new())).await;
    let (kind, _) = next_auto(&mut rx).await;
    let elapsed = start.elapsed();
    eprintln!("vwr_b19_subtitle_visible elapsed={elapsed:?}");
    assert_eq!(kind, mypikpak_domain::playback::SubtitleAutoKind::Cloud);
    assert!(elapsed < budget(Duration::from_millis(800)), "{elapsed:?}");
}

#[tokio::test]
async fn vwr_b19_no_first_frame_delay() {
    let h = Harness::with_subtitle_auto().await;
    let opened = h.open("viewer-1", "v1").await.expect("open");
    let key = opened.key.clone();
    let mut rx = h.subscribe(&key).await.expect("subscribe");
    assert_eq!(
        opened.state.phase,
        mypikpak_domain::playback::PlaybackPhase::Loading
    );
    assert!(h.ports.m8b.selected_tracks.lock().unwrap().is_empty());
    assert!(h.diag.marks.lock().unwrap().is_empty());
    let start = Instant::now();
    h.send_event(playing(&key, vec![subtitle_track("1", "中文", "zh")]))
        .await;
    let dispatch = start.elapsed();
    let (kind, _) = next_auto(&mut rx).await;
    let first_choice = start.elapsed();
    eprintln!("vwr_b19_no_first_frame_delay dispatch={dispatch:?} choice={first_choice:?}");
    assert_eq!(kind, mypikpak_domain::playback::SubtitleAutoKind::Embedded);
    assert!(
        dispatch < budget(Duration::from_millis(50)),
        "dispatch {dispatch:?}"
    );
    assert!(
        first_choice < budget(Duration::from_millis(300)),
        "first automatic choice took {first_choice:?}"
    );
}

async fn frame_samples(h: &Harness, auto: bool) -> Vec<Duration> {
    let mut samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let start = Instant::now();
        let key = h.open("viewer-1", "v1").await.expect("open").key;
        let event = playing(&key, vec![subtitle_track("1", "中文", "zh")]);
        if auto {
            h.send_event(event).await;
        } else {
            assert!(h.service.apply_media_event_sync(event).is_none());
        }
        assert_eq!(
            h.service.bootstrap("viewer-1").unwrap().opened.state.phase,
            mypikpak_domain::playback::PlaybackPhase::Playing
        );
        samples.push(start.elapsed());
        with_timeout("close after frame", h.service.close_window("viewer-1")).await;
    }
    samples.sort();
    samples
}

#[tokio::test]
async fn vwr_b19_first_frame_no_regress() {
    let auto = Harness::with_subtitle_auto().await;
    let off = Harness::new().await;
    let with_auto = frame_samples(&auto, true).await;
    let without = frame_samples(&off, false).await;
    eprintln!("vwr_b19_first_frame_no_regress core_auto={with_auto:?} core_baseline={without:?}");
    assert!(
        with_auto[2] <= without[2] + budget(Duration::from_millis(5)),
        "core frame samples {with_auto:?} vs baseline {without:?}"
    );
}
