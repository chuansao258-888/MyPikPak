//! The film of a start comes from the open player session, never from the page.

use mypikpak_core::playback::{
    ports::OpenedPlayback,
    subtitle_ai::{LanguageCode, StartRequest},
};
use mypikpak_domain::{error::DomainError, playback::SessionKey};

/// Builds the start the service takes. Page fields of the film are ignored.
// reuse-ignore: builds StartRequest from the open player session; StartRequest is the service input
pub fn start_from_session(
    opened: &OpenedPlayback,
    key: &SessionKey,
    source_lang: Option<&str>,
    target_lang: &str,
    ignore_battery: bool,
) -> Result<StartRequest, DomainError> {
    if opened.key != *key {
        return Err(DomainError::StaleSession);
    }
    let index = usize::try_from(opened.film.index).map_err(|_| DomainError::InvalidInput)?;
    let film = opened
        .film
        .items
        .get(index)
        .ok_or(DomainError::InvalidInput)?;
    let source = source_lang.map(LanguageCode::parse).transpose()?;
    let target = LanguageCode::parse(target_lang)?;
    Ok(StartRequest {
        entry: film.entry_id.clone(),
        target,
        source,
        audio_track: opened.state.audio_track.clone(),
        position_ms: opened.state.position_ms,
        duration_ms: opened.state.duration_ms,
        video_name: film.entry_name.clone(),
        parent: film.parent_id.clone(),
        shared: film.entry_id.is_shared(),
        from_player: true,
        ignore_battery,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::playback::{
        EntryId, FilmQueue, MediaCategory, MediaEntryRef, PlaybackId, PlaybackState, WindowLabel,
    };

    fn opened() -> OpenedPlayback {
        OpenedPlayback {
            key: SessionKey {
                playback_id: PlaybackId("p".into()),
                window_label: WindowLabel("viewer".into()),
                generation: 3,
            },
            state: PlaybackState {
                position_ms: 12_000,
                duration_ms: 90_000,
                audio_track: Some("2".into()),
                ..PlaybackState::default()
            },
            film: FilmQueue {
                items: vec![MediaEntryRef {
                    width: None,
                    height: None,
                    entry_id: EntryId("film-1".into()),
                    entry_name: "Film.mp4".into(),
                    category: MediaCategory::Video,
                    parent_id: Some(EntryId("folder".into())),
                    size_bytes: None,
                    modified_at: None,
                }],
                index: 0,
                total: 1,
                truncated: false,
            },
            variants: Vec::new(),
            resume_from_ms: None,
        }
    }

    #[test]
    fn sai_ipc_the_start_takes_the_film_from_the_session() {
        let opened = opened();
        let request =
            start_from_session(&opened, &opened.key, Some("ja"), "zh-Hant", true).unwrap();
        assert_eq!(request.entry.0, "film-1");
        assert_eq!(request.video_name, "Film.mp4");
        assert_eq!(
            request.parent.as_ref().map(|id| id.0.as_str()),
            Some("folder")
        );
        assert_eq!(request.audio_track.as_deref(), Some("2"));
        assert_eq!(request.position_ms, 12_000);
        assert_eq!(request.duration_ms, 90_000);
        assert_eq!(
            request.source.as_ref().map(|code| code.as_str()),
            Some("ja")
        );
        assert_eq!(request.target.as_str(), "zh-Hant");
        assert!(request.ignore_battery);
        assert!(request.from_player);
        assert!(!request.shared);
    }
}
