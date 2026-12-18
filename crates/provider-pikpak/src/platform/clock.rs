//! The provider's single wall-clock read (BE-R7).

use std::time::{SystemTime, UNIX_EPOCH};

/// Current wall-clock instant.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub fn now() -> SystemTime {
    SystemTime::now()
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
