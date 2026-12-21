//! Process-wide bounded diagnostic ring shared by the provider and storage
//! diagnostic modules. Lines are redacted at the recording site; the desktop
//! wiring drains them into the rolling log.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

pub struct BoundedRing {
    cap: usize,
    lines: OnceLock<Mutex<VecDeque<String>>>,
}

impl BoundedRing {
    pub const fn new(cap: usize) -> Self {
        Self {
            cap,
            lines: OnceLock::new(),
        }
    }

    fn lines(&self) -> &Mutex<VecDeque<String>> {
        self.lines.get_or_init(|| Mutex::new(VecDeque::new()))
    }

    /// Records one redacted diagnostic line, keeping the newest `cap` entries.
    // reuse-ignore: shared BoundedRing API for diagnostic rings; the write-ledger record is a different type
    pub fn record(&self, line: String) {
        let Ok(mut q) = self.lines().lock() else {
            return;
        };
        if q.len() == self.cap {
            q.pop_front();
        }
        q.push_back(line);
    }

    /// Takes and returns all buffered lines.
    // reuse-ignore: shared BoundedRing API for diagnostic rings; the subtitle worker drain is a different queue
    pub fn drain(&self) -> Vec<String> {
        let Ok(mut q) = self.lines().lock() else {
            return Vec::new();
        };
        q.drain(..).collect()
    }
}
