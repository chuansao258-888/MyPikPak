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

fn restart_start(paused: bool) -> MediaStart {
    MediaStart {
        account: SYNTHETIC_ACCOUNT.into(),
        grant: StreamGrant::new("g".into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 100,
        muted: false,
        paused,
        audio_track: None,
        subtitle: None,
    }
}

#[tokio::test]
async fn fake_start_emits_one_first_restart() {
    // M8-R98b F2: like the real controller, every successful start is
    // followed by exactly one first-restart `StateChanged` — `Paused` for a
    // paused start — and a failed start emits nothing.
    let fake = FakePlayback::new(PlaybackScenario::ImageOk);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    fake.set_event_sink(tx);

    fake.start(&key(1), restart_start(false))
        .await
        .expect("start ok");
    let event = rx.recv().await.expect("first restart announced");
    assert_eq!(event.session, key(1));
    assert!(matches!(event.kind, PlaybackEventKind::StateChanged));
    let state = event.state.expect("state carried");
    assert_eq!(
        state.phase,
        mypikpak_domain::playback::PlaybackPhase::Playing
    );
    assert!(
        rx.try_recv().is_err(),
        "exactly one StateChanged per successful start"
    );

    fake.start(&key(2), restart_start(true))
        .await
        .expect("paused start ok");
    let paused = rx.recv().await.expect("paused first restart");
    assert_eq!(
        paused.state.expect("state").phase,
        mypikpak_domain::playback::PlaybackPhase::Paused
    );

    // A failed start announces nothing.
    let failing = FakePlayback::new(PlaybackScenario::ReconnectFail);
    let (ftx, mut frx) = tokio::sync::mpsc::unbounded_channel();
    failing.set_event_sink(ftx);
    assert!(failing.start(&key(2), restart_start(false)).await.is_err());
    assert!(
        frx.try_recv().is_err(),
        "a failed start emits no first restart"
    );

    // The opt-out switch is silent even for successful starts.
    let manual = FakePlayback::new(PlaybackScenario::ImageOk);
    let (mtx, mut mrx) = tokio::sync::mpsc::unbounded_channel();
    manual.set_event_sink(mtx);
    manual.set_auto_restart(false);
    manual
        .start(&key(1), restart_start(false))
        .await
        .expect("start ok");
    assert!(mrx.try_recv().is_err(), "auto-restart off stays silent");
}
