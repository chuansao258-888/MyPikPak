//! Shared HTTP client tuning (PERF-R1 addendum / PERF-F18 item 2).
//!
//! One `reqwest::Client` is built per plane (JSON API, content byte plane,
//! OSS data plane) at assembly time and reused by every request on that
//! plane, so connection pooling and TCP behavior belong
//! to one place. The tuning is a value, not a hidden builder mutation: the
//! tests below assert the configuration the planes are built with, and each
//! `new()` funnels its builder through [`apply`] so no plane can drift.

use std::sync::atomic::AtomicU64;
use std::time::Duration;

use mypikpak_domain::{
    http::{ClientPolicy, RedirectMode},
    retry::RetryPolicy,
};

/// The load-bearing knobs every plane's client must carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientTuning {
    /// No latency-bounding Nagle waits on small API requests.
    pub tcp_nodelay: bool,
    /// Idle keep-alive connections the pool retains between requests.
    pub pool_idle_timeout: Duration,
    pub pool_max_idle_per_host: usize,
}

pub const fn client_tuning() -> ClientTuning {
    ClientTuning {
        tcp_nodelay: true,
        pool_idle_timeout: Duration::from_secs(90),
        pool_max_idle_per_host: 16,
    }
}

/// Apply the shared tuning to a plane's builder. Plane-specific timeouts
/// (connect / request) stay with the caller and are set before or after.
pub fn apply(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let tuning = client_tuning();
    // HTTP/2 is deliberately not enabled: reqwest's `http2` feature would add
    // `h2` to the workspace (no new dependencies, PERF-R1 ruling 2026-11-27).
    builder
        .tcp_nodelay(tuning.tcp_nodelay)
        .pool_idle_timeout(tuning.pool_idle_timeout)
        .pool_max_idle_per_host(tuning.pool_max_idle_per_host)
}

// --- Client policies (BE-R9) ------------------------------------------------

const DEFAULT_REDIRECT_LIMIT: u8 = 10;

pub const JSON_REQUEST_TIMEOUT_MS: u64 = 20_000;
pub const JSON_CONNECT_TIMEOUT_MS: u64 = 10_000;
pub const CONTENT_CONNECT_TIMEOUT_MS: u64 = 20_000;
pub const CONTENT_READ_TIMEOUT_MS: u64 = 60_000;
pub const OSS_REQUEST_TIMEOUT_MS: u64 = 600_000;
pub const OSS_CONNECT_TIMEOUT_MS: u64 = 15_000;
pub const OSS_READ_TIMEOUT_MS: u64 = 60_000;
pub const WEB_CONFIG_REQUEST_TIMEOUT_MS: u64 = 10_000;
pub const WEB_CONFIG_CONNECT_TIMEOUT_MS: u64 = 5_000;
pub const PROXY_PROBE_CONNECT_TIMEOUT_MS: u64 = 8_000;
pub const PROXY_PROBE_REQUEST_TIMEOUT_MS: u64 = 12_000;

/// One policy per provider HTTP plane for [`Planes::from_policies`](super::planes::Planes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanePolicies {
    pub json: ClientPolicy,
    pub content: ClientPolicy,
    pub oss: ClientPolicy,
    pub web_config: ClientPolicy,
}

// reuse-ignore: builds domain::http::ClientPolicy values for the per-plane policies (BE-R9)
fn policy(
    connect_timeout_ms: u64,
    request_timeout_ms: Option<u64>,
    read_timeout_ms: Option<u64>,
) -> ClientPolicy {
    ClientPolicy {
        connect_timeout_ms,
        request_timeout_ms,
        read_timeout_ms,
        redirect: RedirectMode::Limited(DEFAULT_REDIRECT_LIMIT),
        user_agent: None,
    }
}

pub fn plane_policies() -> PlanePolicies {
    PlanePolicies {
        json: policy(JSON_CONNECT_TIMEOUT_MS, Some(JSON_REQUEST_TIMEOUT_MS), None),
        content: policy(
            CONTENT_CONNECT_TIMEOUT_MS,
            None,
            Some(CONTENT_READ_TIMEOUT_MS),
        ),
        oss: policy(
            OSS_CONNECT_TIMEOUT_MS,
            Some(OSS_REQUEST_TIMEOUT_MS),
            Some(OSS_READ_TIMEOUT_MS),
        ),
        web_config: policy(
            WEB_CONFIG_CONNECT_TIMEOUT_MS,
            Some(WEB_CONFIG_REQUEST_TIMEOUT_MS),
            None,
        ),
    }
}

pub fn proxy_probe_policy() -> ClientPolicy {
    policy(
        PROXY_PROBE_CONNECT_TIMEOUT_MS,
        Some(PROXY_PROBE_REQUEST_TIMEOUT_MS),
        None,
    )
}

/// Tokio-level bound for the login-page client-id scrape (`identity/web_config.rs`).
pub const WEB_CONFIG_TIMEOUT: Duration = Duration::from_secs(10);
/// One dead-link thumbnail probe budget (`drive_thumbs.rs`).
pub(crate) const DEAD_LINK_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

// --- Provider limits (BE-R10) ----------------------------------------------

pub(crate) const API_DIAG_CAP: usize = 256;
pub(crate) const THUMB_DIAG_CAP: usize = 64;
pub(crate) const PROVIDER_DIAG_CAP: usize = 256;
pub const REFRESH_MARGIN_SECS: u64 = 60;
/// The longest `Retry-After` that is passed on (LUP-B22: the upload gate waits
/// as long as the server asks, up to this limit).
pub const RETRY_AFTER_MAX_MS: u64 = 3_600_000;
/// Caps both the sleep and returned hint of a read that can retry on its own.
pub(crate) const READ_RETRY_AFTER_MAX_MS: u64 = 60_000;
/// LUP-B21: a `ratelimit-reset` above 31 days is a date, not a time to wait.
pub(crate) const UPLOAD_QUOTA_RESET_MAX_SECS: u64 = 2_678_400;
pub(crate) const CHAIN_CACHE_CAP: usize = 16;
pub(crate) const CHAIN_FOLDER_CAP: usize = 128;
pub(crate) const WALK_PAGE_CAP: usize = 20;
pub(crate) const MAX_READ_ATTEMPTS: u8 = 3;
pub(crate) const RETRY_INITIAL_DELAY_MS: u64 = 100;
pub(crate) const RETRY_MAX_DELAY_MS: u64 = 2_000;
pub(crate) const TOKEN_SCOPE_CAP: usize = 4_096;
pub(crate) static RETRY_JITTER_SEQUENCE: AtomicU64 = AtomicU64::new(0);
pub const WRITE_BATCH_IDS_MAX: usize = 100;
pub(crate) const TASK_ACTIVE_PAGE_LIMIT: u32 = 10_000;
pub(crate) const LINK_DEFAULT_TTL_MS: u64 = 600_000;
pub(crate) const DEFAULT_LINK_TTL_SECS: u64 = 1_800;
pub(crate) const NEGATIVE_LINK_TTL_SECS: u64 = 300;
pub(crate) const LINK_PURGE_INTERVAL_SECS: u64 = 600;
pub(crate) const RECENT_WINDOW_SECS: u64 = 30 * 86_400;
pub(crate) const PIKPAK_SERVER_OFFSET_SECS: i32 = 28_800;
pub(crate) const THUMB_TRANSIENT_RETRY_MAX: u32 = 2;
pub(crate) const THUMB_TRANSIENT_BACKOFF_MS: [u64; 2] = [200, 600];
pub(crate) const EXPIRY_SKEW_SECS: u64 = 5;
pub(crate) const BATCH_GET_MAX_QUERY_BYTES: usize = 850;
pub(crate) const BATCH_GET_MAX_IDS: usize = 24;
pub(crate) const REFRESH_CHUNK_CONCURRENCY: usize = 4;
pub(crate) const LARGE_THUMBNAIL_MAX_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const DEAD_LINK_PROBES_PER_WINDOW: usize = 20;
pub(crate) const DEAD_LINK_PROBE_WINDOW_SECS: u64 = 60;
pub(crate) const MAX_FOLDER_PAGES: usize = 1_000;
pub(crate) const LINK_CACHE_CAP: usize = 2_048;
pub(crate) const INITIAL_BUFFER_BYTES: u64 = 64 * 1024;
pub(crate) const PARALLEL_THRESHOLD_BYTES: u64 = 2 * 1024 * 1024;
pub(crate) const OPERATION_TASK_CAP: usize = 1024;
pub(crate) const GRANT_MAP_CAP: usize = 1_024;
pub(crate) const STREAM_EXPIRY_MARGIN_SECS: u64 = 60;
pub(crate) const GET_SHARE_PAGE_CAP: usize = 50;
pub(crate) const RESOLVE_PAGE_CAP: usize = 100;
pub(crate) const POLL_INITIAL_DELAY_MS: u64 = 300;
pub(crate) const POLL_MAX_DELAY_MS: u64 = 5_000;
pub(crate) const POLL_TOTAL_BUDGET_MS: u64 = 60_000;
pub(crate) const DOWNLOAD_HANDLE_CAP: usize = 4_096;
pub(crate) const UPLOAD_SESSION_CAP: usize = 1_024;
pub(crate) const FOLDER_CACHE_CAP: usize = 1_024;
pub(crate) const UPLOAD_PARTS_MAX: u64 = 10_000;
pub(crate) const CREATE_RESEND_MS: [u64; 3] = [1_000, 2_000, 4_000];
pub(crate) const COMPLETE_RESEND_MS: [u64; 2] = [1_000, 2_000];
pub(crate) const RECEIPT_RETRY_MS: [u64; 3] = [1_000, 2_000, 4_000];
/// LC-105 R5, measured 2026-12-29 with 90 files of 64 KB at ten a time: 300 ms
/// 12.5 files/s, 200 ms 13.6, 150 ms 14.1, 100 ms 13.7 and four times the repeats.
pub(crate) const UPLOAD_POLL_INITIAL_MS: u64 = 150;
pub(crate) const UPLOAD_POLL_SECOND_MS: u64 = 600;
pub(crate) const UPLOAD_POLL_MAX_MS: u64 = 5_000;
pub(crate) const UPLOAD_POLL_TOTAL_MS: u64 = 600_000;
pub(crate) const MIN_CHUNK_BYTES: usize = 256 * 1024;
pub(crate) const OSS_PART_CAP: u64 = 10_000;

// --- Large-upload diagnostics limits (LUP-B01..B04, BE-R10) ----------------

/// LUP-B04: per-file `[upload]` lines emit while at most this many uploads are open.
pub(crate) const UPLOAD_PER_FILE_LOG_MAX_OPEN: usize = 200;
/// LUP-B04: a stage taking at least this long always emits a per-file line.
pub(crate) const UPLOAD_SLOW_STAGE_MS: u64 = 2_000;
/// LUP-B02: max accepted characters for a `ratelimit-*` header name or value.
pub(crate) const UPLOAD_QUOTA_FIELD_MAX_CHARS: usize = 64;
/// LUP-B02: fixed cap on tracked distinct `ratelimit-*` header names.
pub(crate) const UPLOAD_QUOTA_HEADER_CAP: usize = 32;
/// LUP-B02: byte length of the desktop quota event prefix
/// (`"op=upload.quota code=ok headers="`).
pub(crate) const UPLOAD_QUOTA_EVENT_PREFIX_BYTES: usize = 32;
/// LUP-B02: max byte length of a rendered quota payload so the full desktop
/// quota line never exceeds `DIAG_MAX_MESSAGE_BYTES`.
pub(crate) const UPLOAD_QUOTA_LINE_MAX_BYTES: usize =
    mypikpak_domain::limits::DIAG_MAX_MESSAGE_BYTES - UPLOAD_QUOTA_EVENT_PREFIX_BYTES;
/// LUP-B02: minimum spacing between unchanged quota lines.
pub(crate) const UPLOAD_QUOTA_INTERVAL: Duration = Duration::from_secs(60);
/// LUP-B03: maximum individual refusal lines emitted per minute.
pub(crate) const UPLOAD_REFUSAL_MAX_PER_MIN: usize = 10;
/// LUP-B03: sliding window for the refusal line rate limit.
pub(crate) const UPLOAD_REFUSAL_WINDOW: Duration = Duration::from_secs(60);
/// Bounded ring capacity for quota and refusal diagnostic lines.
pub(crate) const UPLOAD_DIAG_RING_CAP: usize = 64;
/// Number of tracked upload stages (`probe`, `put`, `part`, `complete`, `poll`, `receipt`).
pub(crate) const UPLOAD_STAGE_COUNT: usize = 6;
/// Fixed upper bounds (ms, inclusive) for per-stage latency histograms (LUP-B01).
pub(crate) const UPLOAD_LATENCY_BUCKET_BOUNDS_MS: [u64; 38] = [
    1,
    2,
    5,
    10,
    15,
    20,
    25,
    30,
    40,
    50,
    60,
    75,
    90,
    100,
    120,
    150,
    180,
    200,
    250,
    300,
    400,
    500,
    650,
    800,
    1_000,
    1_500,
    2_000,
    3_000,
    5_000,
    8_000,
    12_000,
    20_000,
    30_000,
    60_000,
    120_000,
    300_000,
    600_000,
    u64::MAX,
];

// --- Retry policies (BE-R2) ------------------------------------------------

/// Thumbnail content retries: initial attempt + 2 retries, 200/600 ms.
pub(crate) const THUMB_TRANSIENT_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: THUMB_TRANSIENT_RETRY_MAX + 1,
    initial_delay_ms: THUMB_TRANSIENT_BACKOFF_MS[0],
    max_delay_ms: THUMB_TRANSIENT_BACKOFF_MS[1],
    multiplier_x10: 30,
    jitter: false,
    honor_retry_after: false,
};

/// Archive token renewal: one immediate retry after dropping the chain.
pub(crate) const RENEW_ONCE_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: 2,
    initial_delay_ms: 0,
    max_delay_ms: 0,
    multiplier_x10: 10,
    jitter: false,
    honor_retry_after: false,
};

/// Archive list `FILE_LIST_TIMEOUT` retries: initial attempt + 2 retries, 1 s apart (LC-131 R1).
pub(crate) const ARCHIVE_LIST_TIMEOUT_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: 3,
    initial_delay_ms: 1_000,
    max_delay_ms: 1_000,
    multiplier_x10: 10,
    jitter: false,
    honor_retry_after: false,
};

/// Finished-upload entry read: initial attempt + 3 retries, 1/2/4 s.
pub(crate) const RECEIPT_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: RECEIPT_RETRY_MS.len() as u32 + 1,
    initial_delay_ms: RECEIPT_RETRY_MS[0],
    max_delay_ms: RECEIPT_RETRY_MS[2],
    multiplier_x10: 20,
    jitter: false,
    honor_retry_after: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuned_builder_carries_nodelay_and_pool_reuse() {
        let tuning = client_tuning();
        assert!(tuning.tcp_nodelay, "nodelay must stay on for API latency");
        assert!(
            tuning.pool_idle_timeout > Duration::ZERO
                && tuning.pool_idle_timeout < Duration::from_secs(600),
            "idle pool connections must be kept long enough to reuse, not forever"
        );
        assert!(
            tuning.pool_max_idle_per_host > 0,
            "the pooled client must reuse connections per host"
        );
    }
}
