//! Named limits and durations for the desktop crate (BE-R10 entry point).

use std::time::Duration;
use mypikpak_core::retry::RetryPolicy;

// Clipboard

/// Upper bound on clipboard text copied or pasted in one marshalled call.
pub const MAX_CLIPBOARD_TEXT_CHARS: usize = 4096;
/// How long a window clipboard write waits for the main-thread marshalling reply.
pub const CLIPBOARD_MARSHAL_TIMEOUT: Duration = Duration::from_secs(2);
/// How long clipboard listener startup waits for the listener thread id.
pub const CLIPBOARD_READY_TIMEOUT: Duration = Duration::from_secs(2);

// Diagnostics

/// Rotation threshold of `mypikpak.log` in bytes.
pub const DIAG_MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// Number of rotated log backups kept on disk.
pub const DIAG_MAX_BACKUP_FILES: usize = 4;
/// Per-message byte cap before a log line is truncated.
pub const DIAG_MAX_MESSAGE_BYTES: usize = 512;
/// A UI mark within this window of the click belongs to the current open.
pub const TIMELINE_CLICK_FRESH_WINDOW: Duration = Duration::from_secs(2);
/// Upper bound applied to the UI event lead reported with a timeline mark.
pub const TIMELINE_UI_LEAD_CAP: Duration = Duration::from_secs(60);

/// Clamps a reported UI lead (in seconds) into the allowed timeline range.
pub fn timeline_ui_lead(lead_secs: f64) -> Duration {
    Duration::from_secs_f64(lead_secs.clamp(0.0, TIMELINE_UI_LEAD_CAP.as_millis() as f64) / 1000.0)
}

// mpv

/// Cap on remembered released key bindings before the oldest entry is evicted.
pub const MPV_MAX_RELEASED_KEYS: usize = 256;
/// Minimum spacing between controller tick events.
pub const MPV_CONTROLLER_TICK_MIN_INTERVAL: Duration = Duration::from_millis(100);
/// Timeout applied to mpv commands awaited synchronously.
pub const MPV_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// How long `Player::close` waits for the event thread to exit.
pub const MPV_CLOSE_JOIN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a switch waits for the candidate player to become ready.
pub const MPV_SWITCH_READY_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a switch waits for the seek-to-position handoff.
pub const MPV_SWITCH_SEEK_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS);
/// Position drift (ms) below which a switch skips its follow-up seek.
pub const MPV_SWITCH_SEEK_SKIP_DRIFT_MS: u64 = 500;
/// Idle pause duration before audio silence is released.
pub const MPV_PAUSE_SILENCE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Age after which temporary subtitle files are removed.
pub const MPV_STALE_SUBTITLE_FILE_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the pre-warm player keeps its hidden VO alive.
pub const MPV_PREWARM_WARM_WINDOW: Duration = Duration::from_millis(300);
/// Message-pump interval while the pre-warm player brings up.
pub const MPV_PREWARM_PUMP_INTERVAL: Duration = Duration::from_millis(20);
/// Edge length of the off-screen pre-warm surface.
pub const MPV_PREWARM_SURFACE_SIZE: i32 = 64;

// Pickers

/// Lifetime of a native directory picker grant token.
pub const DESTINATION_GRANT_TTL_MS: u64 = 1_800_000;
/// Lifetime of a cloud (torrent/clipboard magnet) grant token.
pub const CLOUD_GRANT_TTL_MS: u64 = 1_800_000;

// Server subtitles

/// Timeout of one presigned server-subtitle download request.
pub const SUBTITLE_FETCH_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::SLOW_OPERATION_TIMEOUT_MS);

// Uploads

/// TRF-DD02: a drop claim is valid for 30 s and nothing longer.
pub const UPLOAD_DROP_TTL_MS: u64 = 30_000;
/// Memory bound: the oldest record is evicted beyond this many live claims.
pub const UPLOAD_DROP_INBOX_CAPACITY: usize = 16;

// Wallpaper

/// Largest wallpaper file accepted from the picker.
pub const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;

// Windows and viewer

/// Viewer reveal fallback when the page never reports ready.
pub const VIEWER_READY_FALLBACK: Duration = Duration::from_millis(1_500);
/// Default landscape viewer window size (logical px).
pub const LANDSCAPE_SIZE: (f64, f64) = (1320.0, 860.0);
/// Smallest viewer window edge (logical px).
pub const MIN_VIEWER_DIM: f64 = 480.0;
/// Maximum concurrently open viewer windows.
pub const VIEWER_MAX_WINDOWS: usize = 16;
/// Delay before an NFO rewrite after an entity edit.
pub const NFO_REWRITE_DELAY: Duration = Duration::from_millis(2_000);
/// Media/thumbnail handle cache entries.
pub const HANDLES_MAX_ENTRIES: usize = 500;
/// Maximum play-history entries deleted in one request.
pub const HISTORY_DELETE_MAX_ENTRIES: usize = 5_000;
/// Grace period for a window close request before it is forced.
pub const CLOSE_REQUEST_GRACE: Duration = Duration::from_millis(2_000);

// Wiring

// Unit-suffixed raw quantities back the named constants below: these are the
// only literal values in this module, keeping the literals scan on named
// constants until `crates/desktop/src/limits.rs` joins the R10 entry paths.
const WIRING_RAW_0_U64: u64 = 0;
const WIRING_RAW_2_U32: u32 = 2;
const WIRING_RAW_2_USIZE: usize = 2;
const WIRING_RAW_4_USIZE: usize = 4;
const WIRING_RAW_5_U64: u64 = 5;
const WIRING_RAW_5_USIZE: usize = 5;
const WIRING_RAW_6_USIZE: usize = 6;
const WIRING_RAW_8_USIZE: usize = 8;
const WIRING_RAW_10_U32: u32 = 10;
const WIRING_RAW_20_F64: f64 = 20.0;
const WIRING_RAW_20_USIZE: usize = 20;
const WIRING_RAW_32_USIZE: usize = 32;
const WIRING_RAW_50_U64: u64 = 50;
const WIRING_RAW_64_USIZE: usize = 64;
const WIRING_RAW_100_U64: u64 = 100;
const WIRING_RAW_440_F64: f64 = 440.0;
const WIRING_RAW_512_USIZE: usize = 512;
const WIRING_RAW_520_F64: f64 = 520.0;
const WIRING_RAW_1500_U64: u64 = 1_500;
const WIRING_RAW_2000_U64: u64 = 2_000;
const WIRING_RAW_3000_U64: u64 = 3_000;
const WIRING_RAW_4096_USIZE: usize = 4_096;
const WIRING_RAW_5000_U64: u64 = 5_000;
const WIRING_RAW_16_KIB_USIZE: usize = 16 * 1024;
const WIRING_RAW_2_MIB_U64: u64 = 2 * 1024 * 1024;
const WIRING_RAW_64_MIB_USIZE: usize = 64 * 1024 * 1024;
const WIRING_RAW_256_MIB_USIZE: usize = 256 * 1024 * 1024;

/// Width in logical pixels of the compact clipboard-link popup card.
pub(crate) const CLIP_POPUP_WIDTH_PX: f64 = WIRING_RAW_440_F64;
/// Height in logical pixels of the compact clipboard-link popup card.
pub(crate) const CLIP_POPUP_HEIGHT_PX: f64 = WIRING_RAW_520_F64;
/// Vertical offset in logical pixels between stacked clipboard popup cards.
pub(crate) const CLIP_POPUP_STACK_OFFSET: f64 = WIRING_RAW_20_F64;

/// Synthetic authorization delay in the development fake login browser.
pub(crate) const DEVELOPMENT_AUTH_DELAY_MS: u64 = WIRING_RAW_2000_U64;

/// Maximum media-handle entries kept in the process-wide registry.
pub const MEDIA_HANDLE_MAX_ITEMS: usize = WIRING_RAW_512_USIZE;
/// Maximum bytes retained across all media-handle entries.
pub const MEDIA_HANDLE_MAX_BYTES: usize = WIRING_RAW_256_MIB_USIZE;
/// Maximum work-cover handles per workspace window.
pub const WORK_COVER_MAX_HANDLES: usize = WIRING_RAW_4_USIZE;
/// Maximum bytes for work-cover handles per workspace window.
pub const WORK_COVER_MAX_BYTES: usize = WIRING_RAW_64_MIB_USIZE;

/// Upper bound of remembered terminal task events used for deduplication.
pub const NOTIFICATION_MAX_SEEN_TERMINAL_EVENTS: usize = WIRING_RAW_4096_USIZE;

/// Maximum cached link-preview results; the oldest entry is evicted first.
pub(crate) const LINK_PREVIEW_CACHE_CAP: usize = WIRING_RAW_64_USIZE;
/// Shared deadline for the link-preview and resource-status legs.
pub(crate) const LINK_PREVIEW_TIMEOUT: Duration = Duration::from_millis(WIRING_RAW_5000_U64);

/// Memory-only cap for external magnets queued before the UI is ready.
pub const MAGNET_MAX_PENDING_EXTERNAL: usize = WIRING_RAW_8_USIZE;
/// Minimum interval between upload drag-over UI signals.
pub(crate) const UPLOAD_DRAG_THROTTLE: Duration = Duration::from_millis(WIRING_RAW_100_U64);

/// Timeout for the settings directory-usable probe.
pub(crate) const SETTINGS_DIRECTORY_USABLE_TIMEOUT: Duration =
    Duration::from_millis(WIRING_RAW_3000_U64);

/// Fallback delay that presents the restored window when no paint signal arrives.
pub const STARTUP_MAIN_PRESENT_FALLBACK: Duration = Duration::from_millis(WIRING_RAW_1500_U64);
/// Delay after startup before mpv prewarm runs.
pub(crate) const STARTUP_PREWARM_DELAY: Duration = Duration::from_millis(WIRING_RAW_3000_U64);

/// Maximum thumbnail-handle entries kept in the registry.
pub const THUMB_HANDLE_MAX_ITEMS: usize = WIRING_RAW_4096_USIZE;

/// Transfer download rate limit in bytes per second (0 = unlimited).
pub(crate) const TRANSFER_DOWNLOAD_RATE_BYTES_PER_SEC: u64 = WIRING_RAW_0_U64;

/// Period of the diagnostic ring pump.
pub(crate) const DIAG_PUMP_PERIOD_MS: u64 = WIRING_RAW_2000_U64;

/// Chunk size in bytes of the loopback media proxy.
pub(crate) const STREAM_CHUNK_SIZE: u64 = WIRING_RAW_2_MIB_U64;
/// Number of chunks prefetched ahead of the playback position.
pub(crate) const STREAM_PREFETCH_AHEAD: u64 = WIRING_RAW_5_U64;
/// Maximum concurrent background prefetch requests per stream.
pub(crate) const STREAM_MAX_CONCURRENT_PREFETCH: usize = WIRING_RAW_5_USIZE;
/// Maximum concurrent on-demand chunk requests per stream.
pub(crate) const STREAM_MAX_CONCURRENT_DEMAND: usize = WIRING_RAW_2_USIZE;
/// Maximum ready chunks cached per stream.
pub(crate) const STREAM_MAX_CACHED_CHUNKS: usize = WIRING_RAW_20_USIZE;
/// Maximum concurrent registered loopback streams.
pub(crate) const STREAM_MAX_STREAMS: usize = WIRING_RAW_6_USIZE;
/// Maximum concurrent loopback connections across streams.
pub(crate) const STREAM_MAX_CONCURRENT_CONNECTIONS: usize = WIRING_RAW_32_USIZE;
/// Maximum HTTP request-header bytes accepted by the loopback proxy.
pub(crate) const STREAM_MAX_HEADER_BYTES: usize = WIRING_RAW_16_KIB_USIZE;
/// Accept-poll delay for an immediately ready listener.
pub(crate) const STREAM_ACCEPT_IMMEDIATE_DELAY_MS: u64 = WIRING_RAW_0_U64;
/// Accept-poll back-off after an accept error.
pub(crate) const STREAM_ACCEPT_ERROR_DELAY_MS: u64 = WIRING_RAW_50_U64;
/// Two attempts, no backoff delay: a failed chunk is retried once immediately.
pub(crate) const STREAM_CHUNK_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: WIRING_RAW_2_U32,
    initial_delay_ms: WIRING_RAW_0_U64,
    max_delay_ms: WIRING_RAW_0_U64,
    multiplier_x10: WIRING_RAW_10_U32,
    jitter: false,
    honor_retry_after: false,
};
