//! Monotonic clock entry (BE-R7): the single core call to `Instant::now`.
//! Returns tokio's monotonic `Instant` so paused-runtime tests keep their
//! virtual clock.

/// Current monotonic instant.
#[allow(clippy::disallowed_methods, reason = "BE-R7 entry point")]
pub(crate) fn monotonic_now() -> tokio::time::Instant {
    tokio::time::Instant::now()
}
