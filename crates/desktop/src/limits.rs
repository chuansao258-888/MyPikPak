//! Named limits, delays and retry policy for the desktop wiring (BE-R10).
//! Single constants module for desktop literals; feature modules import these
//! names instead of inline numbers. Unit-suffixed raw quantities keep one
//! source per value without repeating a literal.

use std::time::Duration;

use mypikpak_core::retry::RetryPolicy;

// Unit-suffixed raw quantities (the only literal values in this module).
const RAW_0_U64: u64 = 0;
const RAW_2_U32: u32 = 2;
const RAW_2_USIZE: usize = 2;
const RAW_4_USIZE: usize = 4;
const RAW_5_U64: u64 = 5;
const RAW_5_USIZE: usize = 5;
const RAW_6_USIZE: usize = 6;
const RAW_8_USIZE: usize = 8;
const RAW_10_U32: u32 = 10;
const RAW_20_F64: f64 = 20.0;
const RAW_20_USIZE: usize = 20;
const RAW_32_USIZE: usize = 32;
const RAW_50_U64: u64 = 50;
const RAW_64_USIZE: usize = 64;
const RAW_100_U64: u64 = 100;
const RAW_440_F64: f64 = 440.0;
const RAW_512_USIZE: usize = 512;
const RAW_520_F64: f64 = 520.0;
const RAW_1500_U64: u64 = 1_500;
const RAW_2000_U64: u64 = 2_000;
const RAW_3000_U64: u64 = 3_000;
const RAW_4096_USIZE: usize = 4_096;
const RAW_5000_U64: u64 = 5_000;
const RAW_16_KIB_USIZE: usize = 16 * 1024;
const RAW_2_MIB_U64: u64 = 2 * 1024 * 1024;
const RAW_64_MIB_USIZE: usize = 64 * 1024 * 1024;
const RAW_256_MIB_USIZE: usize = 256 * 1024 * 1024;

// clipboard popup windows
pub(crate) const POPUP_WIDTH_PX: f64 = RAW_440_F64;
pub(crate) const POPUP_HEIGHT_PX: f64 = RAW_520_F64;
pub(crate) const POPUP_STACK_OFFSET: f64 = RAW_20_F64;

// development fake
pub(crate) const DEVELOPMENT_AUTH_DELAY_MS: u64 = RAW_2000_U64;

// media handles
pub const MEDIA_HANDLE_MAX_ITEMS: usize = RAW_512_USIZE;
pub const MEDIA_HANDLE_MAX_BYTES: usize = RAW_256_MIB_USIZE;
pub const WORK_COVER_MAX_HANDLES: usize = RAW_4_USIZE;
pub const WORK_COVER_MAX_BYTES: usize = RAW_64_MIB_USIZE;

// notifications
pub const MAX_SEEN_TERMINAL_EVENTS: usize = RAW_4096_USIZE;

// link preview
pub(crate) const LINK_PREVIEW_CACHE_CAP: usize = RAW_64_USIZE;
pub(crate) const LINK_PREVIEW_TIMEOUT: Duration = Duration::from_millis(RAW_5000_U64);

// external magnets and drag throttle
pub const MAX_PENDING_EXTERNAL_MAGNETS: usize = RAW_8_USIZE;
pub(crate) const UPLOAD_DRAG_THROTTLE: Duration = Duration::from_millis(RAW_100_U64);

// settings directory check
pub(crate) const DIRECTORY_USABLE_TIMEOUT: Duration = Duration::from_millis(RAW_3000_U64);

// startup presentation and prewarm
pub const MAIN_PRESENT_FALLBACK: Duration = Duration::from_millis(RAW_1500_U64);
pub(crate) const PREWARM_DELAY: Duration = Duration::from_millis(RAW_3000_U64);

// thumbnails
pub const THUMB_HANDLE_MAX_ITEMS: usize = RAW_4096_USIZE;

// transfers (0 = unlimited)
pub(crate) const DOWNLOAD_RATE_BYTES_PER_SEC: u64 = RAW_0_U64;

// diagnostics pump
pub(crate) const DIAG_PUMP_PERIOD_MS: u64 = RAW_2000_U64;

// stream proxy (loopback media proxy, protocol chunks)
pub(crate) const CHUNK_SIZE: u64 = RAW_2_MIB_U64;
pub(crate) const PREFETCH_AHEAD: u64 = RAW_5_U64;
pub(crate) const MAX_CONCURRENT_PREFETCH: usize = RAW_5_USIZE;
pub(crate) const MAX_CONCURRENT_DEMAND: usize = RAW_2_USIZE;
pub(crate) const MAX_CACHED_CHUNKS: usize = RAW_20_USIZE;
pub(crate) const MAX_STREAMS: usize = RAW_6_USIZE;
pub(crate) const MAX_CONCURRENT_CONNECTIONS: usize = RAW_32_USIZE;
pub(crate) const MAX_HEADER_BYTES: usize = RAW_16_KIB_USIZE;
pub(crate) const STREAM_ACCEPT_ERROR_DELAY_MS: u64 = RAW_50_U64;
/// Two attempts, no backoff delay: a failed chunk is retried once immediately.
pub(crate) const STREAM_CHUNK_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: RAW_2_U32,
    initial_delay_ms: RAW_0_U64,
    max_delay_ms: RAW_0_U64,
    multiplier_x10: RAW_10_U32,
    jitter: false,
    honor_retry_after: false,
};
