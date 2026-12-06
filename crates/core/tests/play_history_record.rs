mod playback_common;

use mypikpak_core::playback::{PROGRESS_FLUSH_MS, PlayHistoryStore};
use mypikpak_domain::playback::HistoryWriteVerdict;
use mypikpak_domain::playback::{
    HistoryClearScope, HistoryFilter, MediaCategory, PlaybackId, ProgressReason, SessionKey,
    WindowLabel,
};
use playback_common::*;

fn key(generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId(format!("p-h{generation}")),
        window_label: WindowLabel("viewer-h".into()),
        generation,
    }
}

fn pic_entry(id: &str, category: MediaCategory) -> mypikpak_domain::playback::MediaEntryRef {
    entry(id, category, None)
}

#[tokio::test]
async fn tick_is_throttled_to_the_flush_interval() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .expect("begin");
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness
        .history
        .record_progress(&key, &video, 1_000, 60_000, ProgressReason::Tick)
        .unwrap();
    // Just below the flush interval the tick must not reach the store.
    harness.clock.advance(PROGRESS_FLUSH_MS - 1);
    harness
        .history
        .record_progress(&key, &video, 3_000, 60_000, ProgressReason::Tick)
        .unwrap();
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .unwrap()
            .position_ms,
        1_000
    );
    // At the interval it flushes.
    harness.clock.advance(1);
    harness
        .history
        .record_progress(&key, &video, 3_000, 60_000, ProgressReason::Tick)
        .unwrap();
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .unwrap()
            .position_ms,
        3_000
    );
}

#[tokio::test]
async fn pause_seek_switch_close_and_ended_flush_immediately() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .unwrap();
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness
        .history
        .record_progress(&key, &video, 1_000, 60_000, ProgressReason::Tick)
        .unwrap();
    for (reason, position) in [
        (ProgressReason::Pause, 3_000),
        (ProgressReason::Seek, 5_000),
        (ProgressReason::Switch, 7_000),
        (ProgressReason::Close, 9_000),
        (ProgressReason::Ended, 11_000),
    ] {
        // No clock advance: only an immediate reason can write this soon after.
        harness
            .history
            .record_progress(&key, &video, position, 60_000, reason)
            .unwrap();
        assert_eq!(
            harness
                .store
                .row("account-a", "entry-a")
                .unwrap()
                .position_ms,
            position,
            "{reason:?} must flush immediately"
        );
    }
}

#[tokio::test]
async fn position_change_below_one_second_is_not_written() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .unwrap();
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness
        .history
        .record_progress(&key, &video, 1_000, 60_000, ProgressReason::Pause)
        .unwrap();
    harness.clock.advance(PROGRESS_FLUSH_MS);
    harness
        .history
        .record_progress(&key, &video, 1_500, 60_000, ProgressReason::Tick)
        .unwrap();
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .unwrap()
            .position_ms,
        1_000
    );
    assert_eq!(harness.store.rows_for("account-a").len(), 1);
}

#[tokio::test]
async fn near_end_position_is_stored_as_zero_and_stays_resumable() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .unwrap();
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness
        .history
        .record_progress(&key, &video, 55_000, 60_000, ProgressReason::Pause)
        .unwrap();
    let row = harness.store.row("account-a", "entry-a").expect("row");
    assert_eq!(row.position_ms, 0);
    assert_eq!(
        row.status,
        mypikpak_domain::playback::HistoryStatus::Resumable
    );
}

#[tokio::test]
async fn fb_1c_non_video_progress_is_not_recorded() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "pic-a")
        .unwrap();
    let picture = pic_entry("pic-a", MediaCategory::Audio);
    let verdict = harness
        .history
        .record_progress(&key, &picture, 1_000, 0, ProgressReason::Pause)
        .unwrap();
    assert_eq!(verdict, HistoryWriteVerdict::Recorded);
    assert!(harness.store.rows_for("account-a").is_empty());
}

#[tokio::test]
async fn storage_failure_does_not_advance_the_throttle() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .unwrap();
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness.store.set_fail_writes(true);
    assert_eq!(
        harness
            .history
            .record_progress(&key, &video, 1_000, 60_000, ProgressReason::Pause),
        Err(mypikpak_domain::error::DomainError::StorageFailed)
    );
    harness.store.set_fail_writes(false);
    // The failed attempt consumed no throttle window, so this tick is due now.
    let verdict = harness
        .history
        .record_progress(&key, &video, 1_000, 60_000, ProgressReason::Tick)
        .unwrap();
    assert_eq!(verdict, HistoryWriteVerdict::Recorded);
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .unwrap()
            .position_ms,
        1_000
    );
}

#[tokio::test]
async fn stale_epoch_stops_further_writes_of_that_session() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .unwrap();
    // Bump the epoch behind the service's back: the store itself reports StaleEpoch.
    harness
        .store
        .clear("account-a", &HistoryClearScope::All)
        .expect("store clear");
    let video = pic_entry("entry-a", MediaCategory::Video);
    assert_eq!(
        harness
            .history
            .record_progress(&key, &video, 1_000, 60_000, ProgressReason::Pause)
            .unwrap(),
        HistoryWriteVerdict::StaleEpoch
    );
    // The session remembered the stale epoch; further writes never touch the store.
    harness.clock.advance(PROGRESS_FLUSH_MS);
    assert_eq!(
        harness
            .history
            .record_progress(&key, &video, 5_000, 60_000, ProgressReason::Tick)
            .unwrap(),
        HistoryWriteVerdict::StaleSession
    );
    assert!(harness.store.rows_for("account-a").is_empty());
}

#[tokio::test]
async fn new_session_after_clear_writes_again() {
    let harness = Harness::new().await;
    let old_key = key(1);
    harness
        .history
        .begin_session(old_key.clone(), "account-a", "entry-a")
        .unwrap();
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness
        .history
        .record_progress(&old_key, &video, 1_000, 60_000, ProgressReason::Pause)
        .unwrap();
    let (token, affected) = harness
        .history
        .issue_clear_token(&harness.session_id, HistoryClearScope::All)
        .unwrap();
    assert_eq!(affected, 1);
    let (deleted, new_epoch) = harness
        .history
        .clear(&harness.session_id, HistoryClearScope::All, &token)
        .unwrap();
    assert_eq!((deleted, new_epoch), (1, 1));
    let new_key = key(2);
    harness
        .history
        .begin_session(new_key.clone(), "account-a", "entry-a")
        .unwrap();
    assert_eq!(
        harness
            .history
            .record_progress(&new_key, &video, 5_000, 60_000, ProgressReason::Pause)
            .unwrap(),
        HistoryWriteVerdict::Recorded
    );
    assert_eq!(
        harness
            .store
            .row("account-a", "entry-a")
            .unwrap()
            .position_ms,
        5_000
    );
}

#[tokio::test]
async fn fb_1c_opening_an_image_does_not_create_a_history_row() {
    let harness = Harness::new().await;
    let opened = harness.open("viewer-a", "p1").await.expect("open image");
    assert_eq!(opened.resume_from_ms, None);
    assert!(harness.store.row("account-a", "p1").is_none());
    // Progress events for images remain outside playback history.
    harness.clock.advance(PROGRESS_FLUSH_MS * 2);
    harness.send_event(tick(&opened.key, 9_000)).await;
    assert!(harness.store.row("account-a", "p1").is_none());
}

#[tokio::test]
async fn fb_1c_audio_open_and_progress_do_not_create_history_rows() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "audio-a")
        .unwrap();
    let audio = pic_entry("audio-a", MediaCategory::Audio);
    harness
        .history
        .record_open(&key, &audio, 0, 60_000)
        .unwrap();
    harness
        .history
        .record_progress(&key, &audio, 3_000, 60_000, ProgressReason::Pause)
        .unwrap();
    assert!(harness.store.row("account-a", "audio-a").is_none());
}

#[tokio::test]
async fn resumable_filter_excludes_images_and_zero_positions() {
    let harness = Harness::new().await;
    harness
        .store
        .seed("account-a", resumable_row("entry-a", 7_000));
    harness.store.seed("account-a", resumable_row("entry-b", 0));
    harness.store.seed(
        "account-a",
        mypikpak_domain::playback::HistoryEntry {
            entry_id: mypikpak_domain::playback::EntryId("pic-a".into()),
            entry_name: "pic".into(),
            category: MediaCategory::Image,
            position_ms: 0,
            duration_ms: 0,
            status: mypikpak_domain::playback::HistoryStatus::Resumable,
            updated_at: 9,
        },
    );
    let resumable = harness
        .history
        .list(&harness.session_id, HistoryFilter::Resumable)
        .expect("list");
    assert_eq!(
        resumable
            .iter()
            .map(|r| r.entry_id.0.as_str())
            .collect::<Vec<_>>(),
        ["entry-a"],
        "only video rows with a real position are resumable (FB-1c)"
    );
    assert_eq!(
        harness
            .history
            .list(&harness.session_id, HistoryFilter::All)
            .expect("all")
            .len(),
        2
    );
}

#[tokio::test]
async fn near_end_row_is_not_in_the_resumable_filter() {
    let harness = Harness::new().await;
    let key = key(1);
    harness
        .history
        .begin_session(key.clone(), "account-a", "entry-a")
        .unwrap();
    let video = pic_entry("entry-a", MediaCategory::Video);
    harness
        .history
        .record_progress(&key, &video, 55_000, 60_000, ProgressReason::Pause)
        .unwrap();
    let row = harness.store.row("account-a", "entry-a").expect("row");
    assert_eq!(
        row.position_ms, 0,
        "watched to the end stores position zero"
    );
    assert_eq!(
        harness
            .history
            .list(&harness.session_id, HistoryFilter::Resumable)
            .expect("list")
            .len(),
        0,
        "a zero-position row is not offered for resume (FB-1c)"
    );
    // Open therefore resumes nowhere: the position-0 filter keeps it None.
    assert_eq!(
        harness
            .history
            .list(&harness.session_id, HistoryFilter::Resumable)
            .expect("list")
            .iter()
            .find(|r| r.entry_id.0 == "entry-a")
            .map(|r| r.position_ms)
            .unwrap_or(0),
        0
    );
}
