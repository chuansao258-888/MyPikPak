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
    pub(super) _permit: tokio::sync::OwnedSemaphorePermit,
}

impl Drop for OpenGateGuard<'_> {
    fn drop(&mut self) {
        let mut gates = self.service.open_gates.lock().unwrap();
        let prune = if let Some(gate) = gates.get_mut(&self.window) {
            gate.waiters -= 1;
            gate.waiters == 0
        } else {
            false
        };
        if prune
            && !self
                .service
                .windows
                .lock()
                .unwrap()
                .contains_key(&self.window)
        {
            gates.remove(&self.window);
        }
    }
}

impl PlaybackService {
    pub(super) async fn enter_open_gate(&self, window: &str) -> OpenGateGuard<'_> {
        let lock = {
            let mut gates = self.open_gates.lock().unwrap();
            let gate = gates.entry(window.to_owned()).or_insert_with(|| OpenGate {
                lock: Arc::new(tokio::sync::Semaphore::new(1)),
                waiters: 0,
            });
            gate.waiters += 1;
            Arc::clone(&gate.lock)
        };
        let _permit = lock.acquire_owned().await.expect("open gate never closed");
        OpenGateGuard {
            service: self,
            window: window.to_owned(),
            _permit,
        }
    }

    pub fn open_gate_count(&self) -> usize {
        self.open_gates.lock().unwrap().len()
    }

    pub(super) fn prune_open_gate(&self, window: &str) {
        let mut gates = self.open_gates.lock().unwrap();
        if gates.get(window).is_some_and(|gate| gate.waiters == 0) {
            gates.remove(window);
        }
    }

    pub(super) fn prune_open_gates(&self) {
        let mut gates = self.open_gates.lock().unwrap();
        let windows = self.windows.lock().unwrap();
        gates.retain(|window, gate| gate.waiters > 0 || windows.contains_key(window));
    }
}
