use std::sync::Arc;

use super::PlaybackService;

/// Per-window open serialization (M8-R24) with a waiter count so the entry can
/// be dropped once the window is closed and nobody waits (M8A-45).
pub(super) struct OpenGate {
    pub(super) lock: Arc<tokio::sync::Semaphore>,
    pub(super) waiters: usize,
}

pub(super) struct OpenGateGuard<'a> {
    pub(super) service: &'a PlaybackService,
    pub(super) window: String,
    pub(super) _permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl Drop for OpenGateGuard<'_> {
    fn drop(&mut self) {
        self.service.leave_open_gate(&self.window);
    }
}

/// Registers a waiter on the gate's semaphore. M8-R98b-4: the open gate can
/// be cancelled by the shared open deadline while the permit is awaited, so
/// the registration must also be undone on cancellation, not only after the
/// permit was taken.
struct OpenGateWaiter<'a> {
    service: &'a PlaybackService,
    window: String,
    consumed: bool,
}

impl Drop for OpenGateWaiter<'_> {
    fn drop(&mut self) {
        if !self.consumed {
            self.service.leave_open_gate(&self.window);
        }
    }
}

impl PlaybackService {
    pub(super) async fn enter_open_gate(&self, window: &str) -> OpenGateGuard<'_> {
        let (lock, window) = {
            let mut gates = crate::shared::sync::lock(&self.open_gates);
            let gate = gates.entry(window.to_owned()).or_insert_with(|| OpenGate {
                lock: Arc::new(tokio::sync::Semaphore::new(
                    crate::limits::OPEN_GATE_PERMITS,
                )),
                waiters: 0,
            });
            gate.waiters += 1;
            (Arc::clone(&gate.lock), window.to_owned())
        };
        let mut registered = OpenGateWaiter {
            service: self,
            window: window.clone(),
            consumed: false,
        };
        let _permit = lock.acquire_owned().await.ok();
        // From here the guard's drop owns the waiter count.
        registered.consumed = true;
        OpenGateGuard {
            service: self,
            window,
            _permit,
        }
    }

    fn leave_open_gate(&self, window: &str) {
        let mut gates = crate::shared::sync::lock(&self.open_gates);
        let prune = if let Some(gate) = gates.get_mut(window) {
            gate.waiters -= 1;
            gate.waiters == 0
        } else {
            false
        };
        if prune && !crate::shared::sync::lock(&self.windows).contains_key(window) {
            gates.remove(window);
        }
    }

    pub fn open_gate_count(&self) -> usize {
        crate::shared::sync::lock(&self.open_gates).len()
    }

    pub(super) fn prune_open_gate(&self, window: &str) {
        let mut gates = crate::shared::sync::lock(&self.open_gates);
        if gates.get(window).is_some_and(|gate| gate.waiters == 0) {
            gates.remove(window);
        }
    }

    pub(super) fn prune_open_gates(&self) {
        let mut gates = crate::shared::sync::lock(&self.open_gates);
        let windows = crate::shared::sync::lock(&self.windows);
        gates.retain(|window, gate| gate.waiters > 0 || windows.contains_key(window));
    }
}
