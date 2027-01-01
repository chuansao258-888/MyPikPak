//! Client connection policy.

use mypikpak_core::retry::RetryPolicy;
use mypikpak_domain::limits::CONTROL_CONNECT_TIMEOUT_MS;

const CONNECT_TRIES: u32 = 301;
const FIRST_TRY: u32 = 1;
const CONNECT_MULTIPLIER: u32 = 10;
const CONNECT_INTERVAL_MS: u64 = CONTROL_CONNECT_TIMEOUT_MS / (CONNECT_TRIES - FIRST_TRY) as u64;

pub(crate) const CONNECT_RETRY: RetryPolicy = RetryPolicy {
    max_attempts: CONNECT_TRIES,
    initial_delay_ms: CONNECT_INTERVAL_MS,
    max_delay_ms: CONNECT_INTERVAL_MS,
    multiplier_x10: CONNECT_MULTIPLIER,
    jitter: false,
    honor_retry_after: false,
};
