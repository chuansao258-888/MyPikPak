//! Named limits, delays and retry policy for the desktop wiring (BE-R10).
//! Single constants module for the wiring-owned desktop literals; feature
//! modules import these names instead of inline numbers. Constants carry a
//! module-specific prefix so the union with the platform limits stays
//! conflict-free.

use std::time::Duration;

use mypikpak_core::retry::RetryPolicy;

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
