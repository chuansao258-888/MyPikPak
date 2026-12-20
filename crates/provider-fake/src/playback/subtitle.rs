//! Deterministic server subtitle fixtures and the offline fetcher.

use std::sync::atomic::Ordering;

use mypikpak_core::playback::{PickedSubtitle, PinFuture, ServerSubtitleFetcher};
use mypikpak_domain::{error::DomainError, playback::ServerSubtitleMatch};

use super::{FakePlayback, PlaybackScenario};

pub const SYNTHETIC_GCID: &str = "synthetic-video-gcid";
pub const SERVER_SUBTITLE_NAME: &str = "DEMO-server-subtitle";
const DEMO_ASS: &[u8] = b"[Events]\nDialogue: 0,0:00:00.00,0:00:02.00,Default,,0,0,0,,DEMO-line\n";

pub(super) fn server_matches(
    scenario: PlaybackScenario,
    gcid: &str,
) -> Result<Vec<ServerSubtitleMatch>, DomainError> {
    match scenario {
        PlaybackScenario::ServerSubtitleError => Err(DomainError::NetworkFailed),
        PlaybackScenario::ServerSubtitleEmpty => Ok(Vec::new()),
        _ if gcid != SYNTHETIC_GCID => Ok(Vec::new()),
        _ => Ok(vec![ServerSubtitleMatch {
            gcid: "synthetic-subtitle-gcid".into(),
            cid: "synthetic-subtitle-gcid".into(),
            url: "https://subtitle.invalid/demo.ass".into(),
            ext: "ass".into(),
            name: if scenario == PlaybackScenario::SubtitleAuto {
                "Synthetic Video.chs".into()
            } else {
                SERVER_SUBTITLE_NAME.into()
            },
            duration: Some(59_000),
            languages: vec![String::new()],
            source: Some(1),
            score: Some(1.0),
            fingerprintf_score: Some(0.0),
        }]),
    }
}

impl ServerSubtitleFetcher for FakePlayback {
    fn fetch<'a>(
        &'a self,
        subtitle: &'a ServerSubtitleMatch,
    ) -> PinFuture<'a, Result<PickedSubtitle, DomainError>> {
        self.counters.fetch_subtitle.fetch_add(1, Ordering::Relaxed);
        let fail = self.scenario == PlaybackScenario::SubtitleReadFail;
        let file_name = format!("{}.{}", subtitle.name, subtitle.ext);
        Box::pin(async move {
            if fail {
                return Err(DomainError::SubtitleUnavailable);
            }
            Ok(PickedSubtitle {
                file_name,
                bytes: DEMO_ASS.to_vec(),
            })
        })
    }
}
pub(super) fn add_auto_fixture(fixture: &mut super::PlaybackFixture) {
    use mypikpak_domain::playback::{EntryId, MediaCategory};
    for entry in fixture
        .entries
        .iter_mut()
        .filter(|entry| matches!(entry.entry_id.0.as_str(), "demo-video" | "demo-video-2"))
    {
        entry.entry_name.push_str(".mp4");
    }
    for (id, name) in [
        ("auto-utf8", "Synthetic Video.srt"),
        ("auto-gb18030", "Ｓｅｃｏｎｄ Synthetic Video.srt"),
        ("auto-chs", "Synthetic Video.chs.srt"),
    ] {
        let Some(mut entry) = fixture
            .entries
            .iter()
            .find(|entry| entry.entry_id.0 == "demo-video")
            .cloned()
        else {
            continue;
        };
        entry.entry_id = EntryId(id.into());
        entry.entry_name = name.into();
        entry.category = MediaCategory::Text;
        fixture.entries.push(entry);
    }
}

pub(super) fn auto_tracks() -> Vec<mypikpak_domain::playback::MediaTrack> {
    use mypikpak_domain::playback::{MediaTrack, TrackKind};
    vec![MediaTrack {
        track_id: "1".into(),
        kind: TrackKind::Subtitle,
        label: "简体中文".into(),
        language: Some("zh".into()),
        embedded: true,
        ff_index: Some(2),
        forced: false,
    }]
}

pub(super) fn auto_text(id: &str) -> Option<&'static [u8]> {
    match id {
        "auto-utf8" | "auto-chs" => Some("1\n00:00:00,000 --> 00:00:01,000\n字幕\n".as_bytes()),
        "auto-gb18030" => Some(b"1\n00:00:00,000 --> 00:00:01,000\n\xd7\xd6\xc4\xbb\n"),
        _ => None,
    }
}
