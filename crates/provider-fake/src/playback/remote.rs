use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use mypikpak_core::playback::{
    DefaultAppOpener, FilmSource, HostActionSink, MediaBytes, MediaContent, MediaStart,
    PlayHistoryRemote, PlaybackRemote, SubtitleSource, TextBytes,
    ports::{MediaDescriptor, PinFuture, SiblingsPage},
};
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    playback::{
        EntryId, MediaCategory, MediaEntryRef, MediaVariant, PlaybackEvent, PlaybackEventKind,
        PlaybackPhase, PlaybackRate, ServerPlayEvent, ServerPlayPage, ServerSubtitleMatch,
        SessionKey, StreamGrant, TrackKind, VariantLabel, ViewerHostAction,
    },
};

use crate::drive::{Node, Tree};

use super::{
    Counts, PlaybackCounters, PlaybackFixture, PlaybackScenario, SYNTHETIC_GCID,
    subtitle::server_matches,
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
    play_events: Mutex<Vec<ServerPlayEvent>>,
    next_play_event: AtomicU64,
    pub released_keys: Mutex<Vec<SessionKey>>,
    pub sink_calls: Mutex<Vec<(ViewerHostAction, EntryId, SessionKey)>>,
    pub started_with: Mutex<Vec<(SessionKey, MediaStart)>>,
    pub seek_positions: Mutex<Vec<u64>>,
    pub rates: Mutex<Vec<PlaybackRate>>,
    pub volumes: Mutex<Vec<(u8, bool)>>,
    pub selected_tracks: Mutex<Vec<(TrackKind, Option<String>)>>,
    pub loaded_subtitles: Mutex<Vec<SubtitleSource>>,
    pub switched_variants: Mutex<Vec<MediaStart>>,
    pub launched_external: Mutex<Vec<(String, EntryId, StreamGrant)>>,
    image_attempted: AtomicBool,
    drive_tree: Option<Arc<Mutex<Tree>>>,
    /// M8-R98b F2: real mpv reports the first `PLAYBACK_RESTART` as one
    /// `StateChanged` per start; the fake must behave the same so
    /// `is_blocked_phase` gating is exercised identically. Assembled
    /// harnesses set the sink and drain or pump the channel.
    event_sink: Mutex<Option<tokio::sync::mpsc::UnboundedSender<PlaybackEvent>>>,
    auto_restart_disabled: AtomicBool,
}

fn node_to_media_entry(node: &Node) -> Option<MediaEntryRef> {
    let category = match node.entry.category {
        EntryCategory::Video => MediaCategory::Video,
        EntryCategory::Image => MediaCategory::Image,
        EntryCategory::Audio => MediaCategory::Audio,
        EntryCategory::Doc | EntryCategory::Other if is_text_like_name(&node.entry.name) => {
            MediaCategory::Text
        }
        _ => return None,
    };
    Some(MediaEntryRef {
        width: node.entry.width,
        height: node.entry.height,
        entry_id: EntryId(node.entry.id.0.clone()),
        entry_name: node.entry.name.clone(),
        category,
        parent_id: node.parent.as_ref().map(|p| EntryId(p.clone())),
        size_bytes: node.entry.size_bytes,
        modified_at: node.entry.modified_at.clone(),
    })
}

impl FakePlayback {
    pub fn new(scenario: PlaybackScenario) -> Self {
        let mut fixture = PlaybackFixture::default();
        if scenario == PlaybackScenario::SubtitleAuto {
            super::subtitle::add_auto_fixture(&mut fixture);
        }
        let find = |id: &str| fixture.entries.iter().find(|item| item.entry_id.0 == id);
        let mut play_events = Vec::new();
        match scenario {
            PlaybackScenario::ResumeAvailable | PlaybackScenario::LateProgressAfterClear => {
                if let Some(video) = find("demo-video") {
                    play_events.push(ServerPlayEvent {
                        event_id: "seed-demo-video".into(),
                        file_id: video.entry_id.0.clone(),
                        entry: Some(video.clone()),
                        play_seconds: RESUME_POSITION_MS / 1_000,
                        play_duration: DEMO_DURATION_MS / 1_000,
                        updated_time: "synthetic".into(),
                        thumbnail: None,
                        unavailable: false,
                    });
                }
            }
            PlaybackScenario::HistorySeededBothStatuses => {
                if let Some(video) = find("demo-video") {
                    play_events.push(ServerPlayEvent {
                        event_id: "seed-demo-video".into(),
                        file_id: video.entry_id.0.clone(),
                        entry: Some(video.clone()),
                        play_seconds: RESUME_POSITION_MS / 1_000,
                        play_duration: DEMO_DURATION_MS / 1_000,
                        updated_time: "synthetic".into(),
                        thumbnail: None,
                        unavailable: false,
                    });
                }
                play_events.push(ServerPlayEvent {
                    event_id: "seed-deleted-video".into(),
                    file_id: "demo-deleted-video".into(),
                    entry: None,
                    play_seconds: 0,
                    play_duration: 0,
                    updated_time: "synthetic".into(),
                    thumbnail: None,
                    unavailable: true,
                });
            }
            _ => {}
        }
        Self {
            scenario,
            counters: Arc::new(PlaybackCounters::default()),
            fixture,
            play_events: Mutex::new(play_events),
            next_play_event: AtomicU64::new(1),
            released_keys: Mutex::new(Vec::new()),
            sink_calls: Mutex::new(Vec::new()),
            started_with: Mutex::new(Vec::new()),
            seek_positions: Mutex::new(Vec::new()),
            rates: Mutex::new(Vec::new()),
            volumes: Mutex::new(Vec::new()),
            selected_tracks: Mutex::new(Vec::new()),
            loaded_subtitles: Mutex::new(Vec::new()),
            switched_variants: Mutex::new(Vec::new()),
            launched_external: Mutex::new(Vec::new()),
            image_attempted: AtomicBool::new(false),
            drive_tree: None,
            event_sink: Mutex::new(None),
            auto_restart_disabled: AtomicBool::new(false),
        }
    }

    pub fn with_drive_tree(scenario: PlaybackScenario, tree: Arc<Mutex<Tree>>) -> Self {
        Self {
            drive_tree: Some(tree),
            ..Self::new(scenario)
        }
    }

    /// Routes the fake's synthetic first-restart events (see `event_sink`).
    pub fn set_event_sink(&self, sink: tokio::sync::mpsc::UnboundedSender<PlaybackEvent>) {
        *self.event_sink.lock().unwrap() = Some(sink);
    }

    /// M8-R98b F2: the auto-restart is ON by default, matching mpv. Tests that
    /// must observe `Loading` before the restart turn it off and drive the
    /// event themselves.
    pub fn set_auto_restart(&self, on: bool) {
        self.auto_restart_disabled
            .store(!on, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn auto_restart_enabled(&self) -> bool {
        !self
            .auto_restart_disabled
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The event the real controller emits at the first `PLAYBACK_RESTART`
    /// (M8-R96 A): `Playing`, or `Paused` for a paused start.
    pub(crate) fn emit_first_restart(&self, key: &SessionKey, start: &MediaStart) {
        let Some(sink) = self.event_sink.lock().unwrap().clone() else {
            return;
        };
        let phase = if start.paused {
            PlaybackPhase::Paused
        } else {
            PlaybackPhase::Playing
        };
        let _ = sink.send(PlaybackEvent {
            session: key.clone(),
            kind: PlaybackEventKind::StateChanged,
            state: Some(mypikpak_domain::playback::PlaybackState {
                phase,
                position_ms: start.position_ms,
                duration_ms: DEMO_DURATION_MS,
                tracks: if self.scenario == PlaybackScenario::SubtitleAuto && key.generation == 1 {
                    super::subtitle::auto_tracks()
                } else {
                    Vec::new()
                },
                ..Default::default()
            }),
            position_ms: Some(start.position_ms),
            tracks: None,
            film: None,
        });
    }

    pub fn counts(&self) -> Counts {
        self.counters.snapshot()
    }

    fn descriptor_for(&self, entry: &MediaEntryRef) -> MediaDescriptor {
        let all_unselectable = self.scenario == PlaybackScenario::VariantAllUnselectable;
        MediaDescriptor {
            // M8-R22: images carry no duration, so they never become resumable.
            duration_ms: match entry.category {
                MediaCategory::Image | MediaCategory::Text => 0,
                _ => DEMO_DURATION_MS,
            },
            variants: match entry.category {
                MediaCategory::Image | MediaCategory::Text => Vec::new(),
                _ => vec![
                    MediaVariant {
                        variant_id: "original".into(),
                        label: VariantLabel::Original,
                        selectable: !all_unselectable,
                    },
                    MediaVariant {
                        variant_id: "720p".into(),
                        label: VariantLabel::P720,
                        selectable: !all_unselectable,
                    },
                ],
            },
        }
    }

    fn find_entry(&self, account: &str, entry: &EntryId) -> Option<MediaEntryRef> {
        if let Some(found) = self
            .fixture
            .entries
            .iter()
            .find(|item| item.entry_id == *entry)
        {
            return Some(found.clone());
        }
        let tree = self.drive_tree.as_ref()?;
        tree.lock()
            .unwrap()
            .get(account)
            .and_then(|nodes| nodes.get(&entry.0))
            .and_then(node_to_media_entry)
    }
}

impl PlayHistoryRemote for FakePlayback {
    fn list_play<'a>(
        &'a self,
        page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>> {
        let offset = page_token
            .and_then(|token| token.parse::<usize>().ok())
            .unwrap_or(0);
        let events = self.play_events.lock().unwrap().clone();
        Box::pin(async move {
            let page = events
                .iter()
                .skip(offset)
                .take(50)
                .cloned()
                .collect::<Vec<_>>();
            let next =
                (offset + page.len() < events.len()).then(|| (offset + page.len()).to_string());
            Ok(ServerPlayPage {
                events: page,
                next_page_token: next,
            })
        })
    }

    fn report_play<'a>(
        &'a self,
        file_id: &'a str,
        duration_s: u64,
        position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        let entry = self
            .fixture
            .entries
            .iter()
            .find(|entry| entry.entry_id.0 == file_id && entry.category == MediaCategory::Video)
            .cloned();
        let event_id = self
            .next_play_event
            .fetch_add(1, Ordering::Relaxed)
            .to_string();
        Box::pin(async move {
            let entry = entry.ok_or(DomainError::DriveNotFound)?;
            let mut events = self.play_events.lock().unwrap();
            events.retain(|event| {
                event
                    .entry
                    .as_ref()
                    .is_none_or(|old| old.entry_id.0 != file_id)
            });
            events.insert(
                0,
                ServerPlayEvent {
                    event_id,
                    file_id: file_id.to_owned(),
                    entry: Some(entry),
                    play_seconds: position_s,
                    play_duration: duration_s,
                    updated_time: "synthetic".into(),
                    thumbnail: None,
                    unavailable: false,
                },
            );
            Ok(())
        })
    }

    fn delete_play<'a>(&'a self, ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            self.play_events
                .lock()
                .unwrap()
                .retain(|event| !ids.iter().any(|id| id == &event.event_id));
            Ok(())
        })
    }

    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async move {
            self.play_events.lock().unwrap().clear();
            Ok(())
        })
    }
}

impl PlaybackRemote for FakePlayback {
    fn resolve<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        self.counters.resolve.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(account, entry);
        let descriptor = found.as_ref().map(|entry| self.descriptor_for(entry));
        let fail_once = self.scenario == PlaybackScenario::ImageLoadFailOnce
            && !self.image_attempted.swap(true, Ordering::AcqRel);
        Box::pin(async move {
            let descriptor = descriptor.ok_or(DomainError::DriveNotFound)?;
            if fail_once {
                // Frame 199: the image read fails once, the retry succeeds (200).
                return Err(DomainError::SourceUnreadable);
            }
            Ok(descriptor)
        })
    }

    fn refresh<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        _variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        let prev = self.counters.refresh.fetch_add(1, Ordering::Relaxed);
        let expired = self.scenario == PlaybackScenario::StreamExpired && prev >= 1;
        let found = self.find_entry(account, entry).is_some();
        Box::pin(async move {
            if expired || !found {
                // Frame 194: in this scenario the expired grant cannot be renewed.
                return Err(DomainError::NetworkFailed);
            }
            Ok(StreamGrant::new("synthetic-refresh-grant".into()))
        })
    }

    fn content_id<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        self.counters.content_id.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(account, entry).is_some();
        Box::pin(async move {
            found
                .then(|| SYNTHETIC_GCID.to_owned())
                .ok_or(DomainError::DriveNotFound)
        })
    }

    fn server_subtitles<'a>(
        &'a self,
        _account: &'a str,
        gcid: &'a str,
        _name: &'a str,
        _duration_ms: u64,
    ) -> PinFuture<'a, Result<Vec<ServerSubtitleMatch>, DomainError>> {
        self.counters
            .server_subtitles
            .fetch_add(1, Ordering::Relaxed);
        let result = server_matches(self.scenario, gcid);
        Box::pin(async move { result })
    }
}

impl FilmSource for FakePlayback {
    fn entry<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>> {
        self.counters.entry.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(account, entry);
        Box::pin(async move { found.ok_or(DomainError::DriveNotFound) })
    }

    fn siblings<'a>(
        &'a self,
        account: &'a str,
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
        if let Some(ref tree) = self.drive_tree {
            let mut seen: HashSet<String> =
                items.iter().map(|item| item.entry_id.0.clone()).collect();
            let guard = tree.lock().unwrap();
            if let Some(nodes) = guard.get(account) {
                let mut drive_items: Vec<MediaEntryRef> = nodes
                    .values()
                    .filter_map(node_to_media_entry)
                    .filter(|item| {
                        item.category == category
                            && item.parent_id.as_ref().map(|p| &p.0) == parent.map(|p| &p.0)
                            && seen.insert(item.entry_id.0.clone())
                    })
                    .collect();
                drive_items.sort_by(|a, b| a.entry_id.0.cmp(&b.entry_id.0));
                items.extend(drive_items);
            }
        }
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
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.counters.read_image.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(account, entry);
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
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.counters.read_thumbnail.fetch_add(1, Ordering::Relaxed);
        let found = self.find_entry(account, entry);
        Box::pin(async move {
            let _ = found.ok_or(DomainError::DriveNotFound)?;
            Ok(MediaBytes {
                bytes: SYNTHETIC_PNG.to_vec(),
                mime: "image/png".to_owned(),
            })
        })
    }

    fn text<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        let found = self.find_entry(account, entry);
        Box::pin(async move {
            let entry = found.ok_or(DomainError::DriveNotFound)?;
            if entry.category != MediaCategory::Text {
                return Err(DomainError::InvalidInput);
            }
            if self.scenario == PlaybackScenario::SubtitleAuto
                && let Some(bytes) = super::subtitle::auto_text(&entry.entry_id.0)
            {
                return Ok(TextBytes {
                    bytes: bytes.to_vec(),
                    truncated: false,
                });
            }
            Ok(TextBytes {
                bytes: b"Synthetic text viewer content".to_vec(),
                truncated: false,
            })
        })
    }
}

fn is_text_like_name(name: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        "txt", "md", "log", "json", "csv", "xml", "yaml", "yml", "ini", "srt", "ass", "vtt", "nfo",
        "js", "ts", "py", "rs", "go", "java", "c", "cpp", "h", "sh", "ps1", "bat", "html", "css",
    ];
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}
