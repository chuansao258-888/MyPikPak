#![allow(dead_code)]

use mypikpak_core::playback::subtitle_auto::{SubtitleCandidate, pair_cloud_candidates};
use mypikpak_domain::playback::{
    EntryId, MediaCategory, MediaEntryRef, MediaTrack, PlaybackEvent, PlaybackEventKind,
    PlaybackPhase, PlaybackState, SessionKey, SubtitleAutoKind, TrackKind,
};
use tokio::sync::mpsc::UnboundedReceiver;

use super::playback_common::{Harness, with_timeout};

pub const SRT: &[u8] = b"1\n00:00:00,000 --> 00:00:01,000\nhello\n";
pub const VIDEO_ID: &str = "mv";

pub fn movie_entry() -> MediaEntryRef {
    MediaEntryRef {
        width: None,
        height: None,
        entry_id: EntryId(VIDEO_ID.into()),
        entry_name: "movie.mkv".into(),
        category: MediaCategory::Video,
        parent_id: Some(EntryId("root".into())),
        size_bytes: None,
        modified_at: None,
    }
}

pub fn add_movie(h: &Harness) {
    let mut entries = h.ports.entries.lock().unwrap();
    if !entries.iter().any(|item| item.entry_id.0 == VIDEO_ID) {
        entries.push(movie_entry());
    }
}

pub fn cloud(id: &str, name: &str) -> MediaEntryRef {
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

pub fn subtitle_track(id: &str, label: &str, language: &str) -> MediaTrack {
    MediaTrack {
        track_id: id.into(),
        kind: TrackKind::Subtitle,
        label: label.into(),
        language: Some(language.into()),
        embedded: true,
        ff_index: Some(1),
        forced: false,
    }
}

pub fn playing(key: &SessionKey, tracks: Vec<MediaTrack>) -> PlaybackEvent {
    PlaybackEvent {
        session: key.clone(),
        kind: PlaybackEventKind::StateChanged,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Playing,
            duration_ms: 60_000,
            tracks: tracks.clone(),
            ..PlaybackState::default()
        }),
        position_ms: Some(0),
        tracks: Some(tracks),
        film: None,
    }
}

/// Opens `viewer-1` on `v1`, subscribes, then delivers the first playing
/// restart that carries the controller's track list.
pub async fn open_with_tracks(
    h: &Harness,
    tracks: Vec<MediaTrack>,
) -> (SessionKey, UnboundedReceiver<PlaybackEvent>) {
    add_movie(h);
    let opened = h.open("viewer-1", VIDEO_ID).await.expect("open");
    let key = opened.key.clone();
    let rx = h.subscribe(&key).await.expect("subscribe");
    h.send_event(playing(&key, tracks)).await;
    (key, rx)
}

pub async fn next_auto(rx: &mut UnboundedReceiver<PlaybackEvent>) -> (SubtitleAutoKind, String) {
    with_timeout("auto selection", async {
        loop {
            let event = rx.recv().await.expect("event stream");
            if let PlaybackEventKind::SubtitleAutoSelected { kind, label } = event.kind {
                return (kind, label);
            }
        }
    })
    .await
}

pub fn embedded(key: &str) -> SubtitleCandidate {
    SubtitleCandidate {
        kind: mypikpak_core::playback::subtitle_auto::SubtitleCandidateKind::Embedded,
        key: key.into(),
        label: key.into(),
        language: None,
        forced: false,
        ff_index: Some(1),
    }
}

pub fn candidates_for(video: &str, items: &[MediaEntryRef]) -> Vec<SubtitleCandidate> {
    pair_cloud_candidates(video, items)
}

pub fn text_call_count(h: &Harness) -> usize {
    h.ports.media.text_calls().len()
}

pub async fn settle(ms: u64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}
