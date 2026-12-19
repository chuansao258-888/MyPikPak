//! The provider's single wall-clock read (BE-R7).

use std::time::{SystemTime, UNIX_EPOCH};

/// Current wall-clock instant.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub fn now() -> SystemTime {
    SystemTime::now()
}

/// Current monotonic instant (BE-R7): the single provider call to `Instant::now`.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub fn monotonic_now() -> std::time::Instant {
    std::time::Instant::now()
}

/// Seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Seconds since the Unix epoch as a signed integer (OSS signing).
pub fn now_unix_i64() -> i64 {
    now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}
