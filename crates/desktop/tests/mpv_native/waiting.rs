//! Bounded condition waiting for the mpv_native fake: tests never sleep a
//! fixed duration to wait for something to happen; they wait up to
//! `WAIT_TIMEOUT` for the condition and report a normal failure on timeout.

use std::ffi::CString;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::fake_ffi::{FakeMpvApi, QueuedEvent};

/// Upper bound for every fake/test wait: long enough for a loaded machine,
/// short enough that a broken invariant fails instead of hanging.
pub const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
/// Poll interval for `wait_until`/`wait_until_async`.
pub const WAIT_POLL: Duration = Duration::from_millis(2);

/// Lock a fake mutex without letting a poisoned lock abort the process: a
/// panic elsewhere in the fake must degrade to a normal test failure.
pub fn lock_ok<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Block (on a non-async test thread) until `cond` holds or the bounded
/// timeout elapses; a timeout is reported as a normal test failure.
pub fn wait_until(desc: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while !cond() {
        assert!(
            Instant::now() < deadline,
            "condition not met within {WAIT_TIMEOUT:?}: {desc}"
        );
        std::thread::sleep(WAIT_POLL);
    }
}

/// `await`-based variant for tests driving a tokio runtime: yields to the
/// runtime so tasks (pump, timers, controllers) can run while waiting.
pub async fn wait_until_async(desc: &str, mut cond: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    while !cond() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met within {WAIT_TIMEOUT:?}: {desc}"
        );
        tokio::time::sleep(WAIT_POLL).await;
    }
}

impl FakeMpvApi {
    /// Number of `create` calls whose handles are registered.
    pub fn handles_count(&self) -> usize {
        lock_ok(&self.handles).len()
    }

    /// Read a snapshot of one fake handle's state under its (poison-tolerant)
    /// lock; waits for the handle to exist.
    pub fn snapshot<T>(
        &self,
        idx: usize,
        read: impl FnOnce(&super::fake_ffi::FakeHandleState) -> T,
    ) -> T {
        let st = self.handle(idx);
        read(&lock_ok(&st))
    }

    /// True once the handle received a synchronous command starting with `verb`.
    pub fn command_seen(&self, idx: usize, verb: &str) -> bool {
        self.snapshot(idx, |g| {
            g.commands
                .iter()
                .any(|c| c.first().map(String::as_str) == Some(verb))
        })
    }

    /// True once `set_property_string(name, value)` reached the handle.
    pub fn prop_set_seen(&self, idx: usize, name: &str, value: &str) -> bool {
        self.snapshot(idx, |g| {
            g.options_set.iter().any(|(k, v)| k == name && v == value)
        })
    }

    /// Queue a double-valued property-change event (waits for the handle).
    pub fn push_double(&self, idx: usize, name: &str, val: f64) {
        self.push_event(
            idx,
            QueuedEvent::PropertyDouble {
                name: CString::new(name).unwrap(),
                val,
            },
        );
    }
}
