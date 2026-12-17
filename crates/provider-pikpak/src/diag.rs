//! Provider diagnostic ring (BE-R6 provider half, F3).
//!
//! Provider code records redacted diagnostic lines here instead of writing to
//! stderr (`ops/row_skip.rs`); the desktop wiring drains the ring into the
//! rolling file log. The same bounded ring backs [`crate::api_diag`] and
//! [`crate::thumb_diag`].

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use crate::transport::tuning::PROVIDER_DIAG_CAP;

/// Process-wide bounded diagnostic ring shared by the provider diag modules.
pub(crate) struct BoundedRing {
    cap: usize,
    lines: OnceLock<Mutex<VecDeque<String>>>,
}

impl BoundedRing {
    pub(crate) const fn new(cap: usize) -> Self {
        Self {
            cap,
            lines: OnceLock::new(),
        }
    }

    fn lines(&self) -> &Mutex<VecDeque<String>> {
        self.lines.get_or_init(|| Mutex::new(VecDeque::new()))
    }

    /// Records one redacted diagnostic line, keeping the newest `cap` entries.
    pub(crate) fn record(&self, line: String) {
        let Ok(mut q) = self.lines().lock() else {
            return;
        };
        if q.len() == self.cap {
            q.pop_front();
        }
        q.push_back(line);
    }

    /// Takes and returns all buffered lines.
    pub(crate) fn drain(&self) -> Vec<String> {
        let Ok(mut q) = self.lines().lock() else {
            return Vec::new();
        };
        q.drain(..).collect()
    }
}

static RING: BoundedRing = BoundedRing::new(PROVIDER_DIAG_CAP);

/// Records one redacted diagnostic line, keeping the newest `CAP` entries.
pub fn record(line: String) {
    RING.record(line);
}

/// Takes and returns all buffered lines.
pub fn drain() -> Vec<String> {
    RING.drain()
}
