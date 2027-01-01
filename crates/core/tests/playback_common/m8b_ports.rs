use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use mypikpak_core::playback::{
    ExternalLauncher, MediaStart, PickedSubtitle, PinFuture, SubtitlePicker, SubtitleSource,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        ExternalPlayer, MediaEntryRef, MediaVariant, PlaybackRate, SessionKey, StreamGrant,
        TrackKind,
    },
};

use super::Latch;

#[derive(Default)]
pub struct M8bRecorder {
    pub variants_override: Mutex<Option<Vec<MediaVariant>>>,
    pub started_with: Mutex<Vec<(SessionKey, MediaStart)>>,
    pub seeks: Mutex<Vec<(SessionKey, u64)>>,
    pub rates: Mutex<Vec<(SessionKey, PlaybackRate)>>,
    pub volumes: Mutex<Vec<(SessionKey, u8, bool)>>,
    pub selected_tracks: Mutex<Vec<(SessionKey, TrackKind, Option<String>)>>,
    pub loaded_subtitles: Mutex<Vec<(SessionKey, SubtitleSource)>>,
    pub updated_subtitles: Mutex<Vec<(SessionKey, String, String)>>,
    pub switched_variants: Mutex<Vec<(SessionKey, MediaStart)>>,
    pub external_players: Mutex<Vec<ExternalPlayer>>,
    pub launched_external: Mutex<Vec<(String, mypikpak_domain::playback::EntryId, StreamGrant)>>,
    pub picked_subtitle: Mutex<Option<Result<Option<PickedSubtitle>, DomainError>>>,
    pub picked_windows: Mutex<Vec<String>>,
    pub seek_calls: AtomicUsize,
    pub set_rate_calls: AtomicUsize,
    pub set_volume_calls: AtomicUsize,
    pub select_track_calls: AtomicUsize,
    pub load_subtitle_calls: AtomicUsize,
    pub switch_variant_calls: AtomicUsize,
    pub pick_subtitle_calls: AtomicUsize,
    pub list_external_calls: AtomicUsize,
    pub launch_external_calls: AtomicUsize,
    pub fail_switch_variant: AtomicBool,
    pub fail_load_subtitle: AtomicBool,
    pub seek_gate: Mutex<Option<Arc<Latch>>>,
    pub switch_gate: Mutex<Option<Arc<Latch>>>,
    pub picker_gate: Mutex<Option<Arc<Latch>>>,
}

impl M8bRecorder {
    pub fn set_variants(&self, variants: Vec<MediaVariant>) {
        *self.variants_override.lock().unwrap() = Some(variants);
    }

    pub fn gate_next_seek(&self, gate: Arc<Latch>) {
        *self.seek_gate.lock().unwrap() = Some(gate);
    }

    pub fn gate_next_switch(&self, gate: Arc<Latch>) {
        *self.switch_gate.lock().unwrap() = Some(gate);
    }

    pub fn gate_next_picker(&self, gate: Arc<Latch>) {
        *self.picker_gate.lock().unwrap() = Some(gate);
    }

    pub fn set_picked_subtitle(&self, result: Result<Option<PickedSubtitle>, DomainError>) {
        *self.picked_subtitle.lock().unwrap() = Some(result);
    }

    pub fn set_external_players(&self, players: Vec<ExternalPlayer>) {
        *self.external_players.lock().unwrap() = players;
    }
}

pub struct M8bAuxPorts(pub Arc<M8bRecorder>);

impl SubtitlePicker for M8bAuxPorts {
    fn pick<'a>(
        &'a self,
        window_label: &'a str,
    ) -> PinFuture<'a, Result<Option<PickedSubtitle>, DomainError>> {
        self.0.pick_subtitle_calls.fetch_add(1, Ordering::Relaxed);
        self.0
            .picked_windows
            .lock()
            .unwrap()
            .push(window_label.to_owned());
        let gate = self.0.picker_gate.lock().unwrap().take();
        let result = self
            .0
            .picked_subtitle
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| {
                Ok(Some(PickedSubtitle {
                    file_name: "demo.srt".to_owned(),
                    bytes: b"1\n00:00:00,000 --> 00:00:01,000\nhello\n".to_vec(),
                }))
            });
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            result
        })
    }
}

impl ExternalLauncher for M8bAuxPorts {
    fn list(&self) -> PinFuture<'_, Result<Vec<ExternalPlayer>, DomainError>> {
        self.0.list_external_calls.fetch_add(1, Ordering::Relaxed);
        let players = self.0.external_players.lock().unwrap().clone();
        Box::pin(async move { Ok(players) })
    }

    fn launch<'a>(
        &'a self,
        app_id: &'a str,
        entry: &'a MediaEntryRef,
        grant: StreamGrant,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        self.0.launch_external_calls.fetch_add(1, Ordering::Relaxed);
        self.0.launched_external.lock().unwrap().push((
            app_id.to_owned(),
            entry.entry_id.clone(),
            grant,
        ));
        Box::pin(async { Ok(()) })
    }
}
