use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, ExternalPlayer, FilmQueue, HistoryClearScope, HistoryCursor, HistoryEntry,
        HistoryFilter, HistoryPage, HistoryWriteVerdict, MediaCategory, MediaEntryRef,
        MediaVariant, PlaybackRate, PlaybackState, ServerPlayPage, ServerSubtitleMatch, SessionKey,
        StreamGrant, SubtitleFormat, TrackKind, ViewerHostAction,
    },
};
use std::{fmt, future::Future, pin::Pin, sync::Arc};

pub const IMAGE_MAX_BYTES: usize = 64 * 1024 * 1024;
pub const THUMB_MAX_BYTES: usize = 1024 * 1024;
pub const TEXT_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const PLAY_HISTORY_PAGE_SIZE: usize = 200;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayHistoryStoreError {
    Failed,
}

pub trait PlayHistoryStore: Send + Sync {
    fn epoch(&self, account: &str) -> Result<u64, PlayHistoryStoreError>;
    fn upsert(
        &self,
        account: &str,
        entry: &HistoryEntry,
        session_epoch: u64,
    ) -> Result<HistoryWriteVerdict, PlayHistoryStoreError>;
    fn list(
        &self,
        account: &str,
        filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, PlayHistoryStoreError>;
    fn list_page(
        &self,
        account: &str,
        filter: HistoryFilter,
        after: Option<HistoryCursor>,
    ) -> Result<HistoryPage, PlayHistoryStoreError>;
    fn count(&self, account: &str, scope: &HistoryClearScope)
    -> Result<u64, PlayHistoryStoreError>;
    fn mark_unavailable(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError>;
    fn mark_available(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError>;
    fn clear(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<(u64, u64), PlayHistoryStoreError>;
}

pub trait PlaybackClock: Send + Sync {
    fn now_ms(&self) -> i64;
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

pub trait PlaybackRemote: Send + Sync {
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

pub const SUBTITLE_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const SUBTITLE_GRANT_LIMIT: usize = 16;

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
