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
            name: SERVER_SUBTITLE_NAME.into(),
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
