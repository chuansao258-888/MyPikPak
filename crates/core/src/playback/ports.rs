use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, ExternalPlayer, FilmQueue, HistoryClearScope, MediaCategory, MediaEntryRef,
        MediaVariant, PlaybackRate, PlaybackState, ServerPlayPage, ServerSubtitleMatch, SessionKey,
        StreamGrant, SubtitleFormat, TrackKind, ViewerHostAction,
    },
};
use std::{fmt, future::Future, pin::Pin, sync::Arc};

pub use crate::limits::IMAGE_MAX_BYTES;
pub use crate::limits::TEXT_MAX_BYTES;
pub use crate::limits::THUMB_MAX_BYTES;
/// COL-3g-3: the work-page hero shows an image's original bytes only up to
/// this cap; anything larger falls back to the SIZE_LARGE rendition.
pub use crate::limits::WORK_COVER_ORIGINAL_MAX_BYTES;

#[derive(Clone, PartialEq, Eq)]
pub struct MediaBytes {
    pub bytes: Vec<u8>,
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBytes {
    pub bytes: Vec<u8>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRead {
    pub text: String,
    pub truncated: bool,
    pub encoding: String,
}

impl fmt::Debug for MediaBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaBytes")
            .field("len", &self.bytes.len())
            .field("mime", &self.mime)
            .finish()
    }
}

pub trait MediaContent: Send + Sync {
    fn image<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>>;
    /// COL-3g-3: read the original with a byte cap; a declared size above the
    /// cap must be refused before any body byte (same class as over-budget).
    fn image_capped<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        _max_bytes: usize,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.image(account, entry)
    }
    fn thumbnail<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>>;
    fn large_thumbnail<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.thumbnail(account, entry)
    }
    fn text<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn image_with_grant<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        _grant: Option<&'a StreamGrant>,
    ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
        self.image(account, entry)
    }
    fn text_with_grant<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        _grant: Option<&'a StreamGrant>,
    ) -> PinFuture<'a, Result<TextBytes, DomainError>> {
        self.text(account, entry)
    }
}

pub type PinFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Remote source and mutation surface for official TYPE_PLAY history events.
pub trait PlayHistoryRemote: Send + Sync {
    fn list_play<'a>(
        &'a self,
        page_token: Option<&'a str>,
    ) -> PinFuture<'a, Result<ServerPlayPage, DomainError>>;
    fn report_play<'a>(
        &'a self,
        file_id: &'a str,
        duration_s: u64,
        position_s: u64,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn delete_play<'a>(&'a self, ids: &'a [String]) -> PinFuture<'a, Result<(), DomainError>>;
    fn clear_play<'a>(&'a self) -> PinFuture<'a, Result<(), DomainError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RememberedSubtitleChoice {
    /// `embedded`, `cloud`, `server`, `off`, or `ai` (SAI-R6).
    pub kind: String,
    pub key: String,
}

pub trait SubtitleChoiceStore: Send + Sync {
    fn get(
        &self,
        account: &str,
        entry_id: &EntryId,
    ) -> Result<Option<RememberedSubtitleChoice>, DomainError>;
    fn set(
        &self,
        account: &str,
        entry_id: &EntryId,
        choice: &RememberedSubtitleChoice,
    ) -> Result<(), DomainError>;
    /// §10.9: remembered choices are purged in the same history-clear path.
    fn clear(&self, _account: &str, _scope: &HistoryClearScope) -> Result<(), DomainError> {
        Ok(())
    }
}

pub trait PlaybackClock: Send + Sync {
    fn now_ms(&self) -> i64;
}

/// FB-12: class of the last upstream chunk transfer failure recorded by the
/// loopback stream proxy for one stream id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpstreamFailureClass {
    /// The CDN refused the range as auth/forbidden/gone (401/403/410).
    AuthExpired,
    /// Timeout, IO, 5xx or a short/incorrect body.
    NetworkFailed,
}

/// FB-12: desktop port linking the loopback stream proxy (records per stream
/// id) to mpv failure classification (reads the stream id of one generation).
pub trait StreamFailureLookup: Send + Sync {
    fn record_stream_failure(&self, stream_id: &str, class: UpstreamFailureClass);
    fn last_stream_failure(&self, stream_id: &str) -> Option<UpstreamFailureClass>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaDescriptor {
    pub duration_ms: u64,
    pub variants: Vec<MediaVariant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedOpen {
    pub entry: MediaEntryRef,
    pub descriptor: MediaDescriptor,
    pub initial_grant: Option<StreamGrant>,
}

/// A direct, expiring media link for background sound extraction.
#[derive(Clone, PartialEq, Eq)]
pub struct SoundLink {
    pub url: String,
    pub expires_at_secs: Option<u64>,
}

impl fmt::Debug for SoundLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SoundLink")
            .field("url", &"[redacted]")
            .field("expires_at_secs", &self.expires_at_secs)
            .finish()
    }
}

pub trait PlaybackRemote: Send + Sync {
    fn sound_link<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<SoundLink, DomainError>>;

    fn history_remote(&self) -> Option<Arc<dyn PlayHistoryRemote>> {
        None
    }
    fn resolve<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>>;
    fn resolve_open<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<ResolvedOpen>, DomainError>> {
        Box::pin(async { Ok(None) })
    }
    fn refresh<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>>;
    fn invalidate_grant<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
        _variant_id: &'a str,
    ) -> PinFuture<'a, ()> {
        Box::pin(async {})
    }

    /// The GCID of the entry's file content, the key of the server subtitle
    /// query. Adapters without that query keep the unsupported default.
    fn content_id<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a EntryId,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    /// MED-01 server subtitle matching (`media.subtitle.fetch`). An empty
    /// list is a normal answer.
    fn server_subtitles<'a>(
        &'a self,
        _account: &'a str,
        _gcid: &'a str,
        _name: &'a str,
        _duration_ms: u64,
    ) -> PinFuture<'a, Result<Vec<ServerSubtitleMatch>, DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiblingsPage {
    pub items: Vec<MediaEntryRef>,
    pub next_cursor: Option<String>,
}

pub trait FilmSource: Send + Sync {
    fn entry<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
    ) -> PinFuture<'a, Result<MediaEntryRef, DomainError>>;
    fn siblings<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalFolderFilm {
    pub complete: bool,
    pub items: Vec<MediaEntryRef>,
}

pub trait LocalFilmSource: Send + Sync {
    fn folder_film(
        &self,
        account: &str,
        parent_id: Option<&EntryId>,
        category: MediaCategory,
    ) -> Option<LocalFolderFilm>;
}

/// Port for loading sibling entries (prev/next queue) for a playback session.
/// A later task can implement this against the local SQLite index; the network
/// adapter implements it via `DRV-01`.
pub trait SiblingSource: Send + Sync {
    fn siblings_page<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>>;
}

pub struct FilmSourceSiblings(pub std::sync::Arc<dyn FilmSource>);

impl SiblingSource for FilmSourceSiblings {
    fn siblings_page<'a>(
        &'a self,
        account: &'a str,
        parent: Option<&'a EntryId>,
        category: MediaCategory,
        cursor: Option<&'a str>,
    ) -> PinFuture<'a, Result<SiblingsPage, DomainError>> {
        self.0.siblings(account, parent, category, cursor)
    }
}

pub use crate::limits::SUBTITLE_GRANT_LIMIT;
pub use crate::limits::SUBTITLE_MAX_BYTES;

#[derive(Clone, PartialEq, Eq)]
pub enum SubtitleStart {
    Embedded(String),
    Local(SubtitleSource),
}

impl fmt::Debug for SubtitleStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Embedded(id) => f.debug_tuple("Embedded").field(id).finish(),
            Self::Local(src) => f.debug_tuple("Local").field(src).finish(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MediaStart {
    pub account: String,
    pub grant: StreamGrant,
    pub variant_id: String,
    pub position_ms: u64,
    pub rate: PlaybackRate,
    pub volume: u8,
    pub muted: bool,
    pub paused: bool,
    pub audio_track: Option<String>,
    pub subtitle: Option<SubtitleStart>,
}

impl fmt::Debug for MediaStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaStart")
            .field("account", &"[REDACTED]")
            .field("grant", &self.grant)
            .field("variant_id", &self.variant_id)
            .field("position_ms", &self.position_ms)
            .field("rate", &self.rate)
            .field("volume", &self.volume)
            .field("muted", &self.muted)
            .field("paused", &self.paused)
            .field("audio_track", &self.audio_track)
            .field("subtitle", &self.subtitle)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SubtitleSource {
    pub grant_id: String,
    pub file_name: String,
    pub format: SubtitleFormat,
    pub text: String,
}

impl fmt::Debug for SubtitleSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubtitleSource")
            .field("grant_id", &self.grant_id)
            .field("file_name", &self.file_name)
            .field("format", &self.format)
            .field("text_len", &self.text.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PickedSubtitle {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for PickedSubtitle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickedSubtitle")
            .field("file_name", &self.file_name)
            .field("len", &self.bytes.len())
            .finish()
    }
}

pub trait SubtitlePicker: Send + Sync {
    fn pick<'a>(
        &'a self,
        window_label: &'a str,
    ) -> PinFuture<'a, Result<Option<PickedSubtitle>, DomainError>>;
}

/// Fetches the bytes of one server subtitle match. The implementation owns
/// the signed link and any local file it creates.
pub trait ServerSubtitleFetcher: Send + Sync {
    fn fetch<'a>(
        &'a self,
        subtitle: &'a ServerSubtitleMatch,
    ) -> PinFuture<'a, Result<PickedSubtitle, DomainError>>;
}

pub trait ExternalLauncher: Send + Sync {
    fn list(&self) -> PinFuture<'_, Result<Vec<ExternalPlayer>, DomainError>>;
    fn launch<'a>(
        &'a self,
        app_id: &'a str,
        entry: &'a MediaEntryRef,
        grant: StreamGrant,
    ) -> PinFuture<'a, Result<(), DomainError>>;
}

pub trait MediaSessionController: Send + Sync {
    fn start<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn play<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
    fn pause<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
    fn seek<'a>(
        &'a self,
        key: &'a SessionKey,
        position_ms: u64,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn set_rate<'a>(
        &'a self,
        key: &'a SessionKey,
        rate: PlaybackRate,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn set_volume<'a>(
        &'a self,
        key: &'a SessionKey,
        volume: u8,
        muted: bool,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn select_track<'a>(
        &'a self,
        key: &'a SessionKey,
        kind: TrackKind,
        track_id: Option<&'a str>,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn load_subtitle<'a>(
        &'a self,
        key: &'a SessionKey,
        source: SubtitleSource,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    /// Replace the contents of an already loaded subtitle and reload it.
    fn update_subtitle<'a>(
        &'a self,
        _key: &'a SessionKey,
        _grant: &'a str,
        _text: &'a str,
    ) -> PinFuture<'a, Result<(), DomainError>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn switch_variant<'a>(
        &'a self,
        key: &'a SessionKey,
        start: MediaStart,
    ) -> PinFuture<'a, Result<(), DomainError>>;
    fn release_once<'a>(&'a self, key: &'a SessionKey) -> PinFuture<'a, Result<(), DomainError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchVariantResult {
    pub opened: OpenedPlayback,
    pub fell_back: bool,
    pub to_variant_id: String,
}

/// SAI: what an AI subtitle run learns of the player. The service calls it for
/// every session and entry; an observer returns at once and keeps no lock.
pub trait PlaybackObserver: Send + Sync {
    fn opened(&self, key: &SessionKey, entry: &MediaEntryRef);
    /// A reconnect or a change of quality; `key` holds the new generation.
    fn generation_changed(&self, key: &SessionKey, entry: &MediaEntryRef);
    /// At most once per second.
    fn position(&self, key: &SessionKey, entry: &MediaEntryRef, position_ms: u64);
    fn buffering(&self, key: &SessionKey, entry: &MediaEntryRef, active: bool);
    fn closed(&self, key: &SessionKey, entry: &MediaEntryRef);
}

/// Default observer: ignores everything.
pub struct NoopPlaybackObserver;

impl PlaybackObserver for NoopPlaybackObserver {
    fn opened(&self, _key: &SessionKey, _entry: &MediaEntryRef) {}
    fn generation_changed(&self, _key: &SessionKey, _entry: &MediaEntryRef) {}
    fn position(&self, _key: &SessionKey, _entry: &MediaEntryRef, _position_ms: u64) {}
    fn buffering(&self, _key: &SessionKey, _entry: &MediaEntryRef, _active: bool) {}
    fn closed(&self, _key: &SessionKey, _entry: &MediaEntryRef) {}
}

pub trait DefaultAppOpener: Send + Sync {
    fn open<'a>(&'a self, entry: &'a EntryId) -> PinFuture<'a, Result<(), DomainError>>;
}

pub trait HostActionSink: Send + Sync {
    fn request<'a>(
        &'a self,
        action: &'a ViewerHostAction,
        entry: &'a MediaEntryRef,
        session: &'a SessionKey,
    ) -> PinFuture<'a, Result<bool, DomainError>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedPlayback {
    pub key: SessionKey,
    pub state: PlaybackState,
    pub film: FilmQueue,
    pub variants: Vec<MediaVariant>,
    pub resume_from_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootstrappedPlayback {
    pub opened: OpenedPlayback,
    pub expected_session_id: String,
}
