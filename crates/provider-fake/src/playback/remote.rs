use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, HostActionSink, MediaBytes, MediaContent, MediaSessionController,
    PlaybackRemote,
    ports::{MediaDescriptor, PinFuture, SiblingsPage},
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, HistoryStatus, MediaCategory, MediaEntryRef, MediaVariant, SessionKey,
        StreamGrant, VariantLabel, ViewerHostAction,
    },
};

use super::{
    Counts, PlaybackCounters, PlaybackFixture, PlaybackScenario, fixtures::FixtureHistory,
};

pub const SYNTHETIC_ACCOUNT: &str = "synthetic-account";
pub const DEMO_DURATION_MS: u64 = 60_000;
pub const RESUME_POSITION_MS: u64 = 15_000;

/// The single programmable fake behind every playback port: scenario-driven
/// effects, exact call counters, no environment or wall clock reads (TEST-01).
pub struct FakePlayback {
    pub scenario: PlaybackScenario,
    pub counters: Arc<PlaybackCounters>,
    pub fixture: PlaybackFixture,
    pub history: Arc<FixtureHistory>,
    pub released_keys: Mutex<Vec<SessionKey>>,
    pub sink_calls: Mutex<Vec<(ViewerHostAction, EntryId, SessionKey)>>,
    image_attempted: AtomicBool,
}

impl FakePlayback {
    pub fn new(scenario: PlaybackScenario) -> Self {
        let fixture = PlaybackFixture::default();
        let history = Arc::new(FixtureHistory::default());
        let find = |id: &str| fixture.entries.iter().find(|item| item.entry_id.0 == id);
        match scenario {
            PlaybackScenario::ResumeAvailable | PlaybackScenario::LateProgressAfterClear => {
                if let Some(video) = find("demo-video") {
                    history.seed(
                        SYNTHETIC_ACCOUNT,
                        video,
                        HistoryStatus::Resumable,
                        RESUME_POSITION_MS,
                    );
                }
            }
            PlaybackScenario::HistorySeededBothStatuses => {
                if let Some(video) = find("demo-video") {
                    history.seed(
                        SYNTHETIC_ACCOUNT,
                        video,
                        HistoryStatus::Resumable,
                        RESUME_POSITION_MS,
                    );
                }
                if let Some(audio) = find("demo-audio") {
                    history.seed(SYNTHETIC_ACCOUNT, audio, HistoryStatus::Unavailable, 0);
                }
            }
            _ => {}
        }
        Self {
            scenario,
            counters: Arc::new(PlaybackCounters::default()),
            fixture,
            history,
            released_keys: Mutex::new(Vec::new()),
            sink_calls: Mutex::new(Vec::new()),
            image_attempted: AtomicBool::new(false),
        }
    }

    pub fn counts(&self) -> Counts {
        self.counters.snapshot()
    }

    fn descriptor_for(entry: &MediaEntryRef) -> MediaDescriptor {
        MediaDescriptor {
            // M8-R22: images carry no duration, so they never become resumable.
            duration_ms: match entry.category {
                MediaCategory::Image => 0,
                _ => DEMO_DURATION_MS,
            },
            variants: match entry.category {
                MediaCategory::Image => Vec::new(),
                _ => vec![MediaVariant {
                    variant_id: "original".into(),
                    label: VariantLabel::Original,
                    selectable: true,
                }],
            },
        }
    }

    fn find_entry(&self, entry: &EntryId) -> Option<MediaEntryRef> {
        self.fixture
            .entries
            .iter()
            .find(|item| item.entry_id == *entry)
            .cloned()
    }
}

impl PlaybackRemote for FakePlayback {
    fn resolve<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        self.counters.resolve.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(entry);
        let fail_once = self.scenario == PlaybackScenario::ImageLoadFailOnce
            && !self.image_attempted.swap(true, Ordering::AcqRel);
        Box::pin(async move {
            let entry = found.ok_or(DomainError::DriveNotFound)?;
            if fail_once {
                // Frame 199: the image read fails once, the retry succeeds (200).
                return Err(DomainError::SourceUnreadable);
            }
            Ok(Self::descriptor_for(&entry))
        })
    }

    fn refresh<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
        _variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        self.counters.refresh.fetch_add(1, Ordering::Relaxed);
        let expired = self.scenario == PlaybackScenario::StreamExpired;
        let found = self.find_entry(entry).is_some();
        Box::pin(async move {
            if expired || !found {
                // Frame 194: in this scenario the expired grant cannot be renewed.
                return Err(DomainError::NetworkFailed);
            }
            Ok(StreamGrant::new("synthetic-refresh-grant".into()))
        })
    }
}

impl FilmSource for FakePlayback {
    fn entry<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        self.counters.entry.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(entry);
        Box::pin(async move { found.ok_or(DomainError::DriveNotFound) })
    }

    fn siblings<'a>(
        &'a self,
        _account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        _cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        self.counters.siblings.fetch_add(1, Ordering::Relaxed);
        let mut items: Vec<MediaEntryRef> = self
            .fixture
            .entries
            .iter()
            .filter(|item| {
                item.category == category
                    && item.parent_id.as_ref().map(|p| &p.0) == parent.map(|p| &p.0)
            })
            .cloned()
            .collect();
        if self.scenario == PlaybackScenario::ImageSingleItem {
            // Frame 201: the film holds only the current image.
            items.truncate(1);
        }
        Box::pin(async move {
            Ok(SiblingsPage {
                items,
                next_cursor: None,
            })
        })
    }
}

impl MediaSessionController for FakePlayback {
    fn start<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.start.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }
    fn play<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.play.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }
    fn pause<'a>(&'a self, _key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.pause.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }
    fn release_once<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.release.fetch_add(1, Ordering::Relaxed);
        // Recording the key makes "released exactly once" assertable per session.
        self.released_keys.lock().unwrap().push(key.clone());
        Box::pin(async { Ok(()) })
    }
}

impl DefaultAppOpener for FakePlayback {
    fn open<'a>(&'a self, _entry: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>> {
        self.counters.default_app.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }
}

impl HostActionSink for FakePlayback {
    fn request<'a>(
        &'a self,
        action: &'a ViewerHostAction,
        entry: &'a MediaEntryRef,
        session: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>> {
        self.counters.host_action.fetch_add(1, Ordering::Relaxed);
        self.sink_calls.lock().unwrap().push((
            action.clone(),
            entry.entry_id.clone(),
            session.clone(),
        ));
        Box::pin(async { Ok(true) })
    }
}

const SYNTHETIC_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0aIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01\x0d\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82";

impl MediaContent for FakePlayback {
    fn image<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.counters.read_image.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(entry);
        Box::pin(async move {
            let _ = found.ok_or(DomainError::DriveNotFound)?;
            Ok(MediaBytes {
                bytes: SYNTHETIC_PNG.to_vec(),
                mime: "image/png".to_owned(),
            })
        })
    }

    fn thumbnail<'a>(
        &'a self,
        _account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.counters.read_thumbnail.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(entry);
        Box::pin(async move {
            let _ = found.ok_or(DomainError::DriveNotFound)?;
            Ok(MediaBytes {
                bytes: SYNTHETIC_PNG.to_vec(),
                mime: "image/png".to_owned(),
            })
        })
    }
}
