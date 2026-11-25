use mypikpak_core::playback::{
    ExternalLauncher, MediaSessionController, MediaStart, PlaybackRemote, SubtitlePicker,
    SubtitleSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, PlaybackEventKind, PlaybackId, PlaybackRate, SessionKey, StreamGrant,
        SubtitleFormat, WindowLabel,
    },
};

use super::super::{FakePlayback, PlaybackScenario, SYNTHETIC_ACCOUNT};

fn key(generation: u64) -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("p-1".into()),
        window_label: WindowLabel("viewer-1".into()),
        generation,
    }
}

#[tokio::test]
async fn m8b_scenarios_are_deterministic() {
    let all_unselectable = FakePlayback::new(PlaybackScenario::VariantAllUnselectable);
    let desc = all_unselectable
        .resolve(SYNTHETIC_ACCOUNT, &EntryId("demo-video".into()))
        .await
        .unwrap();
    assert!(desc.variants.iter().all(|v| !v.selectable));

    let switch_fail = FakePlayback::new(PlaybackScenario::VariantSwitchFail);
    let err = switch_fail
        .switch_variant(
            &key(1),
            MediaStart {
                account: SYNTHETIC_ACCOUNT.into(),
                grant: StreamGrant::new("g".into()),
                variant_id: "720p".into(),
                position_ms: 0,
                rate: PlaybackRate::R1_0,
                volume: 100,
                muted: false,
                paused: false,
                audio_track: None,
                subtitle: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err, DomainError::NetworkFailed);

    let sub_fail = FakePlayback::new(PlaybackScenario::SubtitleReadFail);
    assert_eq!(
        sub_fail.pick("viewer-1").await.unwrap_err(),
        DomainError::SubtitleUnavailable
    );
    assert_eq!(
        sub_fail
            .load_subtitle(
                &key(1),
                SubtitleSource {
                    grant_id: "g".into(),
                    file_name: "a.srt".into(),
                    format: SubtitleFormat::Srt,
                    text: "x".into(),
                },
            )
            .await
            .unwrap_err(),
        DomainError::SubtitleUnavailable
    );

    let reconnect_fail = FakePlayback::new(PlaybackScenario::ReconnectFail);
    assert!(
        reconnect_fail
            .start(
                &key(2),
                MediaStart {
                    account: SYNTHETIC_ACCOUNT.into(),
                    grant: StreamGrant::new("g".into()),
                    variant_id: "original".into(),
                    position_ms: 0,
                    rate: PlaybackRate::R1_0,
                    volume: 100,
                    muted: false,
                    paused: false,
                    audio_track: None,
                    subtitle: None,
                },
            )
            .await
            .is_err()
    );

    let tracks = FakePlayback::new(PlaybackScenario::TracksChanged);
    let ev = tracks.tracks_changed_event(&key(1));
    assert_eq!(ev.kind, PlaybackEventKind::TracksChanged);
    assert_eq!(ev.tracks.unwrap().len(), 2);
    assert_eq!(tracks.list().await.unwrap().len(), 1);
}
