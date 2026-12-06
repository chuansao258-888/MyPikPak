use std::sync::atomic::Ordering;

use mypikpak_core::playback::{
    ExternalLauncher, MediaSessionController, MediaStart, PickedSubtitle, PinFuture,
    SubtitlePicker, SubtitleSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        ExternalPlayer, MediaEntryRef, MediaTrack, PlaybackEvent, PlaybackEventKind, PlaybackRate,
        SessionKey, StreamGrant, TrackKind,
    },
};

use super::{FakePlayback, PlaybackScenario};

impl MediaSessionController for FakePlayback {
    fn start<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.start.fetch_add(1, Ordering::Relaxed);
        self.started_with
            .lock()
            .unwrap()
            .push((key.clone(), start.clone()));
        let fail = self.scenario == PlaybackScenario::ReconnectFail && key.generation > 1;
        let key = key.clone();
        Box::pin(async move {
            if fail {
                return Err(DomainError::NetworkFailed);
            }
            // M8-R98b F2: like the real controller, a successful start is
            // followed by exactly one first-restart `StateChanged`
            // (`Paused` when the start requested paused).
            if self.auto_restart_enabled() {
                self.emit_first_restart(&key, &start);
            }
            Ok(())
        })
    }

    fn play<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.play.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }

    fn pause<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.pause.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }

    fn seek<'a>(
        &'a self,
        _key: &'a SessionKey,
        position_ms: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.seek.fetch_add(1, Ordering::Relaxed);
        self.seek_positions.lock().unwrap().push(position_ms);
        Box::pin(async { Ok(()) })
    }

    fn set_rate<'a>(
        &'a self,
        _key: &'a SessionKey,
        rate: PlaybackRate,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.set_rate.fetch_add(1, Ordering::Relaxed);
        self.rates.lock().unwrap().push(rate);
        Box::pin(async { Ok(()) })
    }

    fn set_volume<'a>(
        &'a self,
        _key: &'a SessionKey,
        volume: u8,
        muted: bool,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.set_volume.fetch_add(1, Ordering::Relaxed);
        self.volumes.lock().unwrap().push((volume, muted));
        Box::pin(async { Ok(()) })
    }

    fn select_track<'a>(
        &'a self,
        _key: &'a SessionKey,
        kind: TrackKind,
        track_id: Option<&'a str>,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.select_track.fetch_add(1, Ordering::Relaxed);
        self.selected_tracks
            .lock()
            .unwrap()
            .push((kind, track_id.map(str::to_owned)));
        Box::pin(async { Ok(()) })
    }

    fn load_subtitle<'a>(
        &'a self,
        _key: &'a SessionKey,
        source: SubtitleSource,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.load_subtitle.fetch_add(1, Ordering::Relaxed);
        self.loaded_subtitles.lock().unwrap().push(source);
        let fail = self.scenario == PlaybackScenario::SubtitleReadFail;
        Box::pin(async move {
            if fail {
                return Err(DomainError::SubtitleUnavailable);
            }
            Ok(())
        })
    }

    fn switch_variant<'a>(
        &'a self,
        _key: &'a SessionKey,
        start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.switch_variant.fetch_add(1, Ordering::Relaxed);
        self.switched_variants.lock().unwrap().push(start);
        let fail = self.scenario == PlaybackScenario::VariantSwitchFail;
        Box::pin(async move {
            if fail {
                return Err(DomainError::NetworkFailed);
            }
            Ok(())
        })
    }

    fn release_once<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.release.fetch_add(1, Ordering::Relaxed);
        self.released_keys.lock().unwrap().push(key.clone());
        Box::pin(async { Ok(()) })
    }
}

impl SubtitlePicker for FakePlayback {
    fn pick<'a>(
        &'a self,
        _window_label: &'a str,
    ) -> PinFuture<'a, Result<Option<PickedSubtitle>, DomainError>> {
        self.counters.pick_subtitle.fetch_add(1, Ordering::Relaxed);
        let fail = self.scenario == PlaybackScenario::SubtitleReadFail;
        Box::pin(async move {
            if fail {
                return Err(DomainError::SubtitleUnavailable);
            }
            Ok(Some(PickedSubtitle {
                file_name: "demo.srt".to_owned(),
                bytes: b"1\n00:00:00,000 --> 00:00:02,000\nDEMO-line\n".to_vec(),
            }))
        })
    }
}

impl ExternalLauncher for FakePlayback {
    fn list(&self) -> PinFuture<'_, Result<Vec<ExternalPlayer>, DomainError>> {
        self.counters.list_external.fetch_add(1, Ordering::Relaxed);
        Box::pin(async {
            Ok(vec![ExternalPlayer {
                app_id: "demo-mpv".to_owned(),
                display_name: "DEMO Player".to_owned(),
            }])
        })
    }

    fn launch<'a>(
        &'a self,
        app_id: &'a str,
        entry: &'a MediaEntryRef,
        grant: StreamGrant,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters
            .launch_external
            .fetch_add(1, Ordering::Relaxed);
        self.launched_external.lock().unwrap().push((
            app_id.to_owned(),
            entry.entry_id.clone(),
            grant,
        ));
        Box::pin(async { Ok(()) })
    }
}

impl FakePlayback {
    pub fn tracks_changed_event(&self, key: &SessionKey) -> PlaybackEvent {
        PlaybackEvent {
            session: key.clone(),
            kind: PlaybackEventKind::TracksChanged,
            state: None,
            position_ms: None,
            film: None,
            tracks: Some(vec![
                MediaTrack {
                    track_id: "a1".to_owned(),
                    kind: TrackKind::Audio,
                    label: "DEMO-Audio-1".to_owned(),
                    language: Some("zh".to_owned()),
                    embedded: true,
                    ff_index: Some(1),
                    forced: false,
                },
                MediaTrack {
                    track_id: "s1".to_owned(),
                    kind: TrackKind::Subtitle,
                    label: "DEMO-Sub-1".to_owned(),
                    language: Some("en".to_owned()),
                    embedded: true,
                    ff_index: Some(1),
                    forced: false,
                },
            ]),
        }
    }
}
