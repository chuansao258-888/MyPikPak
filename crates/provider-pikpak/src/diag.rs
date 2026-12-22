//! Provider diagnostic ring (BE-R6 provider half, F3).
//!
//! Provider code records redacted diagnostic lines here instead of writing to
//! stderr (`ops/row_skip.rs`); the desktop wiring drains the ring into the
//! rolling file log. The same bounded ring backs [`crate::api_diag`] and
//! [`crate::thumb_diag`].

use mypikpak_core::bounded_ring::BoundedRing;

use crate::transport::tuning::PROVIDER_DIAG_CAP;

static RING: BoundedRing = BoundedRing::new(PROVIDER_DIAG_CAP);

/// Records one redacted diagnostic line, keeping the newest `CAP` entries.
pub fn record(line: String) {
    RING.record(line);
}

/// Takes and returns all buffered lines.
pub fn drain() -> Vec<String> {
    RING.drain()
}
