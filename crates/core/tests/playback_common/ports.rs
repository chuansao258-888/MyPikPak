use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, HostActionSink, MediaSessionController, MediaStart,
    PlaybackRemote, SubtitleSource,
    ports::{MediaDescriptor, SiblingsPage},
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackRate, ServerSubtitleMatch,
        SessionKey, StreamGrant, TrackKind, VariantLabel, ViewerHostAction,
    },
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::sync::{Notify, Semaphore};

/// Enter/exit handshake for "call is in flight" tests: the port signals
/// `entered` and then parks on `release` until the test grants a permit.
pub struct Latch {
    pub entered: Notify,
    pub release: Semaphore,
}

impl Latch {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            entered: Notify::new(),
            release: Semaphore::new(0),
        })
    }

    /// Called by the parked port: announces arrival, then waits for the test.
    pub async fn park(&self) {
        self.entered.notify_one();
        let permit = self.release.acquire().await.expect("release permit");
        drop(permit);
    }

    /// Test side: resolve once the port has actually entered the call.
    pub async fn entered(&self) {
        self.entered.notified().await;
    }

    pub fn finish(&self) {
        self.release.add_permits(1);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FilmMode {
    /// Siblings of the requested parent and category, single page.
    #[default]
    Ok,
    /// Two pages chained by cursors.
    Paged,
    /// The listing call fails.
    Fail,
    /// The provider repeats a cursor forever (broken chain).
    DuplicateCursor,
    /// Every page hands out a fresh cursor and never terminates (M8A-41).
    Endless,
}

#[derive(Default)]
pub struct TestPorts {
    pub entries: Mutex<Vec<MediaEntryRef>>,
    pub film_mode: Mutex<FilmMode>,
    pub duration_ms: AtomicUsize,
    pub fail_next_resolve: AtomicBool,
    /// One-shot resolve failure for one entry id (concurrent-open tests).
    pub fail_resolve_for: Mutex<Option<String>>,
    pub fail_start: AtomicBool,
    /// One-shot start failure (step start-failure test).
    pub fail_next_start: AtomicBool,
    /// One-shot start failure bound to one playback id (concurrent opens).
    pub fail_start_for: Mutex<Option<String>>,
    pub fail_refresh: AtomicBool,
    /// One-shot old-generation release failure (M8A-44).
    pub fail_next_release: AtomicBool,
    pub resolve_gate: Mutex<Option<Arc<Latch>>>,
    pub refresh_gate: Mutex<Option<Arc<Latch>>>,
    pub play_gate: Mutex<Option<Arc<Latch>>>,
    pub start_error: Mutex<Option<DomainError>>,
    pub release_gate: Mutex<Option<Arc<Latch>>>,
    pub panic_next_release: AtomicBool,
    pub start_gate: Mutex<Option<Arc<Latch>>>,
    pub entry_gate: Mutex<Option<Arc<Latch>>>,
    pub resolve: AtomicUsize,
    pub refresh: AtomicUsize,
    pub refreshed_variants: Mutex<Vec<String>>,
    pub entry_calls: AtomicUsize,
    pub sibling_calls: AtomicUsize,
    pub text_sibling_calls: AtomicUsize,
    pub play: AtomicUsize,
    pub pause: AtomicUsize,
    pub start: AtomicUsize,
    pub release: AtomicUsize,
    /// Every released session key, in call order.
    pub released_keys: Mutex<Vec<SessionKey>>,
    pub opened: AtomicUsize,
    pub host_requests: Mutex<Vec<(ViewerHostAction, EntryId, SessionKey)>>,
    pub m8b: Arc<super::M8bRecorder>,
    pub subtitles: Arc<super::SubtitleRecorder>,
    pub media: Arc<super::MediaRecorder>,
    pub local_film: Arc<super::LocalFilmRecorder>,
    pub choices: Arc<super::ChoiceRecorder>,
}

impl TestPorts {
    pub fn shared(entries: Vec<MediaEntryRef>) -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(entries),
            duration_ms: AtomicUsize::new(60_000),
            film_mode: Mutex::new(FilmMode::Ok),
            ..Self::default()
        })
    }

    pub fn with_film(&self, mode: FilmMode) {
        *self.film_mode.lock().unwrap() = mode;
    }

    pub fn gate_next_resolve(&self, gate: Arc<Latch>) {
        *self.resolve_gate.lock().unwrap() = Some(gate);
    }

    pub fn gate_next_refresh(&self, gate: Arc<Latch>) {
        *self.refresh_gate.lock().unwrap() = Some(gate);
    }

    pub fn gate_next_play(&self, gate: Arc<Latch>) {
        *self.play_gate.lock().unwrap() = Some(gate);
    }

    pub fn gate_next_start(&self, gate: Arc<Latch>) {
        *self.start_gate.lock().unwrap() = Some(gate);
    }

    pub fn gate_next_entry(&self, gate: Arc<Latch>) {
        *self.entry_gate.lock().unwrap() = Some(gate);
    }

    pub fn fail_resolve_entry(&self, entry: &str) {
        *self.fail_resolve_for.lock().unwrap() = Some(entry.to_owned());
    }

    pub fn fail_start_entry(&self, playback_id: &str) {
        *self.fail_start_for.lock().unwrap() = Some(playback_id.to_owned());
    }

    fn take_resolve_gate(&self) -> Option<Arc<Latch>> {
        self.resolve_gate.lock().unwrap().take()
    }

    fn take_refresh_gate(&self) -> Option<Arc<Latch>> {
        self.refresh_gate.lock().unwrap().take()
    }

    fn take_play_gate(&self) -> Option<Arc<Latch>> {
        self.play_gate.lock().unwrap().take()
    }

    fn take_start_gate(&self) -> Option<Arc<Latch>> {
        self.start_gate.lock().unwrap().take()
    }

    fn take_entry_gate(&self) -> Option<Arc<Latch>> {
        self.entry_gate.lock().unwrap().take()
    }

    fn siblings_of(&self, parent: Option<&EntryId>, category: MediaCategory) -> Vec<MediaEntryRef> {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .filter(|item| {
                item.category == category
                    && (parent.is_none()
                        || item.parent_id.as_ref() == Some(parent.expect("checked")))
            })
            .cloned()
            .collect()
    }
}

impl PlaybackRemote for TestPorts {
    fn sound_link<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a mypikpak_domain::playback::EntryId,
    ) -> mypikpak_core::playback::PinFuture<
        'a,
        Result<mypikpak_core::playback::SoundLink, mypikpak_domain::error::DomainError>,
    > {
        Box::pin(async { Err(mypikpak_domain::error::DomainError::UnsupportedCapability) })
    }

    fn content_id<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<String, DomainError>> {
        Box::pin(async move { Ok(format!("gcid-{}", entry.0)) })
    }

    fn server_subtitles<'a>(
        &'a self,
        _account: &'a str,
        gcid: &'a str,
        name: &'a str,
        duration_ms: u64,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<Vec<ServerSubtitleMatch>, DomainError>> {
        Box::pin(self.subtitles.query(gcid, name, duration_ms))
    }

    fn resolve<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        self.resolve.fetch_add(1, Ordering::Relaxed);
        let gate = self.take_resolve_gate();
        // The scripted failure binds to its entry, not to whoever resolves first.
        let scripted_hit = {
            let mut scripted = self.fail_resolve_for.lock().unwrap();
            if scripted.as_deref() == Some(entry.0.as_str()) {
                scripted.take();
                true
            } else {
                false
            }
        };
        Box::pin(async move {
            let entry = entry.clone();
            if let Some(gate) = gate {
                gate.park().await;
            }
            if self.fail_next_resolve.swap(false, Ordering::AcqRel) || scripted_hit {
                return Err(DomainError::DriveNotFound);
            }
            let known = self
                .entries
                .lock()
                .unwrap()
                .iter()
                .any(|item| item.entry_id == entry);
            if !known {
                return Err(DomainError::DriveNotFound);
            }
            let variants = self
                .m8b
                .variants_override
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| {
                    vec![MediaVariant {
                        variant_id: "original".into(),
                        label: VariantLabel::Original,
                        selectable: true,
                    }]
                });
            Ok(MediaDescriptor {
                duration_ms: self.duration_ms.load(Ordering::Relaxed) as u64,
                variants,
            })
        })
    }

    fn refresh<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        variant_id: &'a str,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<StreamGrant, DomainError>> {
        let call = self.refresh.fetch_add(1, Ordering::Relaxed);
        self.refreshed_variants
            .lock()
            .unwrap()
            .push(variant_id.to_owned());
        let gate = self.take_refresh_gate();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            if self.fail_refresh.load(Ordering::Relaxed) {
                return Err(DomainError::NetworkFailed);
            }
            Ok(StreamGrant::new(format!("synthetic-refresh-{}", call + 1)))
        })
    }
}

impl FilmSource for TestPorts {
    fn entry<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        self.entry_calls.fetch_add(1, Ordering::Relaxed);
        let found = self
            .entries
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.entry_id == *entry)
            .cloned();
        let gate = self.take_entry_gate();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            found.ok_or(DomainError::DriveNotFound)
        })
    }

    fn siblings<'a>(
        &'a self,
        _account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<SiblingsPage, DomainError>> {
        self.sibling_calls.fetch_add(1, Ordering::Relaxed);
        if category == MediaCategory::Text {
            self.text_sibling_calls.fetch_add(1, Ordering::Relaxed);
        }
        let items = self.siblings_of(parent, category);
        let mode = *self.film_mode.lock().unwrap();
        let page = match mode {
            FilmMode::Fail => Err(DomainError::DriveInvalidResponse),
            FilmMode::Ok => Ok(SiblingsPage {
                items,
                next_cursor: None,
            }),
            FilmMode::Paged => {
                let half = items.len().div_ceil(2);
                if cursor.is_none() {
                    Ok(SiblingsPage {
                        items: items[..half].to_vec(),
                        next_cursor: Some("c1".into()),
                    })
                } else {
                    Ok(SiblingsPage {
                        items: items[half..].to_vec(),
                        next_cursor: None,
                    })
                }
            }
            FilmMode::DuplicateCursor => Ok(SiblingsPage {
                items,
                next_cursor: Some("repeat".into()),
            }),
            FilmMode::Endless => Ok(SiblingsPage {
                items,
                next_cursor: Some(format!("c{}", self.sibling_calls.load(Ordering::Relaxed))),
            }),
        };
        Box::pin(async move { page })
    }
}

impl MediaSessionController for TestPorts {
    fn start<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.start.fetch_add(1, Ordering::Relaxed);
        self.m8b
            .started_with
            .lock()
            .unwrap()
            .push((key.clone(), start));
        let gate = self.take_start_gate();
        let error = self.start_error.lock().unwrap().take();
        let scripted = {
            let mut scripted = self.fail_start_for.lock().unwrap();
            if scripted.as_deref() == Some(key.playback_id.0.as_str()) {
                scripted.take();
                true
            } else {
                false
            }
        };
        let sticky = self.fail_start.load(Ordering::Relaxed);
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            if let Some(error) = error {
                return Err(error);
            }
            if self.fail_next_start.swap(false, Ordering::AcqRel) || scripted || sticky {
                return Err(DomainError::NetworkFailed);
            }
            Ok(())
        })
    }

    fn play<'a>(
        &'a self,
        _key: &'a SessionKey,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.play.fetch_add(1, Ordering::Relaxed);
        let gate = self.take_play_gate();
        Box::pin(async {
            if let Some(gate) = gate {
                gate.park().await;
            }
            Ok(())
        })
    }

    fn pause<'a>(
        &'a self,
        _key: &'a SessionKey,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.pause.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }

    fn seek<'a>(
        &'a self,
        key: &'a SessionKey,
        position_ms: u64,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b.seek_calls.fetch_add(1, Ordering::Relaxed);
        self.m8b
            .seeks
            .lock()
            .unwrap()
            .push((key.clone(), position_ms));
        let gate = self.m8b.seek_gate.lock().unwrap().take();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            Ok(())
        })
    }

    fn set_rate<'a>(
        &'a self,
        key: &'a SessionKey,
        rate: PlaybackRate,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b.set_rate_calls.fetch_add(1, Ordering::Relaxed);
        self.m8b.rates.lock().unwrap().push((key.clone(), rate));
        Box::pin(async { Ok(()) })
    }

    fn set_volume<'a>(
        &'a self,
        key: &'a SessionKey,
        volume: u8,
        muted: bool,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b.set_volume_calls.fetch_add(1, Ordering::Relaxed);
        self.m8b
            .volumes
            .lock()
            .unwrap()
            .push((key.clone(), volume, muted));
        Box::pin(async { Ok(()) })
    }

    fn select_track<'a>(
        &'a self,
        key: &'a SessionKey,
        kind: TrackKind,
        track_id: Option<&'a str>,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b.select_track_calls.fetch_add(1, Ordering::Relaxed);
        self.m8b.selected_tracks.lock().unwrap().push((
            key.clone(),
            kind,
            track_id.map(str::to_owned),
        ));
        Box::pin(async { Ok(()) })
    }

    fn load_subtitle<'a>(
        &'a self,
        key: &'a SessionKey,
        source: SubtitleSource,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b.load_subtitle_calls.fetch_add(1, Ordering::Relaxed);
        self.m8b
            .loaded_subtitles
            .lock()
            .unwrap()
            .push((key.clone(), source));
        let fail = self.m8b.fail_load_subtitle.load(Ordering::Relaxed);
        Box::pin(async move {
            if fail {
                return Err(DomainError::SubtitleUnavailable);
            }
            Ok(())
        })
    }

    fn update_subtitle<'a>(
        &'a self,
        key: &'a SessionKey,
        grant: &'a str,
        text: &'a str,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b.updated_subtitles.lock().unwrap().push((
            key.clone(),
            grant.to_owned(),
            text.to_owned(),
        ));
        Box::pin(async { Ok(()) })
    }

    fn switch_variant<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.m8b
            .switch_variant_calls
            .fetch_add(1, Ordering::Relaxed);
        self.m8b
            .switched_variants
            .lock()
            .unwrap()
            .push((key.clone(), start));
        let gate = self.m8b.switch_gate.lock().unwrap().take();
        let fail = self.m8b.fail_switch_variant.load(Ordering::Relaxed);
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            if fail {
                return Err(DomainError::NetworkFailed);
            }
            Ok(())
        })
    }

    fn release_once<'a>(
        &'a self,
        key: &'a SessionKey,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.release.fetch_add(1, Ordering::Relaxed);
        // Recording the released key makes "the right session, exactly once"
        // assertable under races (M8A-31/M8A-32).
        self.released_keys.lock().unwrap().push(key.clone());
        let panic = self.panic_next_release.swap(false, Ordering::AcqRel);
        let fail = self.fail_next_release.swap(false, Ordering::AcqRel);
        let gate = self.release_gate.lock().unwrap().take();
        Box::pin(async move {
            assert!(!panic, "scripted release panic");
            if let Some(gate) = gate {
                tokio::time::timeout(std::time::Duration::from_secs(60), gate.park())
                    .await
                    .expect("release gate timed out");
            }
            if fail {
                return Err(DomainError::NetworkFailed);
            }
            Ok(())
        })
    }
}

impl DefaultAppOpener for TestPorts {
    fn open<'a>(
        &'a self,
        entry: &'a EntryId,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<(), DomainError>> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        let entry = entry.0.clone();
        Box::pin(async move {
            if entry == "missing-entry" {
                return Err(DomainError::FileFailed);
            }
            Ok(())
        })
    }
}

impl HostActionSink for TestPorts {
    fn request<'a>(
        &'a self,
        action: &'a ViewerHostAction,
        entry: &'a mypikpak_domain::playback::MediaEntryRef,
        session: &'a SessionKey,
    ) -> mypikpak_core::playback::PinFuture<'a, Result<bool, DomainError>> {
        self.host_requests.lock().unwrap().push((
            action.clone(),
            entry.entry_id.clone(),
            session.clone(),
        ));
        Box::pin(async { Ok(true) })
    }
}
