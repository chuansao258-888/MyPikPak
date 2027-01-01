mod control;
mod descriptor_cache;
mod diag_port;
mod events;
mod film;
mod gate;
mod history;
mod host_actions;
mod image_cache;
mod media;
mod neighbor_prefetch;
mod open;
pub mod ports;
mod refresh;
mod reopen_resolve;
mod retire;
mod seek_rate;
mod server_subtitle;
mod service;
mod session;
pub mod subtitle_ai;
pub mod subtitle_auto;
mod text;
pub(crate) use text::decode_text;
mod tracks;
mod variant;
mod volume_preference;

pub use crate::limits::HISTORY_MAX_LIST_PAGES;
pub use diag_port::{NoopPlaybackDiag, PlaybackDiag};
pub use events::TICK_THROTTLE_MS;
pub use film::{FILM_PAGE_CAP, FILM_QUEUE_LIMIT, to_drive_category};
pub use history::CLEAR_TOKEN_LIMIT;
pub use history::HistoryService;
pub use history::report_throttle::{PlayProgress, PlayReport, REPORT_INTERVAL_MS, ReportThrottle};
pub use image_cache::{IMAGE_BYTE_CACHE_MAX_BYTES, IMAGE_BYTE_CACHE_MAX_ENTRIES};
pub use open::PLAYBACK_OPEN_TIMEOUT;
pub use ports::{
    BootstrappedPlayback, DefaultAppOpener, ExternalLauncher, FilmSource, FilmSourceSiblings,
    HostActionSink, IMAGE_MAX_BYTES, MediaBytes, MediaContent, MediaDescriptor,
    MediaSessionController, MediaStart, NoopPlaybackObserver, OpenedPlayback, PickedSubtitle,
    PinFuture, PlayHistoryRemote, PlaybackClock, PlaybackObserver, PlaybackRemote,
    RememberedSubtitleChoice, ResolvedOpen, SUBTITLE_GRANT_LIMIT, SUBTITLE_MAX_BYTES,
    ServerSubtitleFetcher, SiblingSource, SiblingsPage, SoundLink, StreamFailureLookup,
    SubtitleChoiceStore, SubtitlePicker, SubtitleSource, SubtitleStart, SwitchVariantResult,
    TEXT_MAX_BYTES, THUMB_MAX_BYTES, TextBytes, TextRead, UpstreamFailureClass,
    WORK_COVER_ORIGINAL_MAX_BYTES,
};
pub use server_subtitle::SERVER_SUBTITLE_MATCH_LIMIT;
pub use service::{
    PlaybackService, STREAM_REFRESH_OPERATION, STREAM_RESOLVE_OPERATION, SUBTITLE_FETCH_OPERATION,
};
pub use subtitle_ai::AiSubtitleSource;
pub use subtitle_auto::AI_SUBTITLE_LABEL;

pub const HISTORY_LIST_OPERATION: &str = "playback.history.list";
pub const HISTORY_REPORT_OPERATION: &str = "playback.history.report";
pub const HISTORY_DELETE_OPERATION: &str = "playback.history.delete";
pub const HISTORY_CLEAR_OPERATION: &str = "playback.history.clear";
pub const HISTORY_OPERATIONS: [&str; 4] = [
    HISTORY_LIST_OPERATION,
    HISTORY_REPORT_OPERATION,
    HISTORY_DELETE_OPERATION,
    HISTORY_CLEAR_OPERATION,
];
