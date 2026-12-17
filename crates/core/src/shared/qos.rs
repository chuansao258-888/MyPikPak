use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::sync::Notify;

#[derive(Default)]
pub struct ForegroundActivityGate {
    active: AtomicUsize,
    idle: Notify,
}

pub struct ForegroundGuard(Arc<ForegroundActivityGate>);

impl ForegroundActivityGate {
    pub fn enter(self: &Arc<Self>) -> ForegroundGuard {
        self.active.fetch_add(1, Ordering::SeqCst);
        ForegroundGuard(Arc::clone(self))
    }

    pub fn active_count(&self) -> usize {
        self.active.load(Ordering::SeqCst)
    }

    pub async fn yield_if_busy(&self, max_wait: Duration) {
        if self.active_count() == 0 {
            return;
        }
        let deadline = crate::shared::retry::sleep_for(max_wait);
        tokio::pin!(deadline);
        loop {
            let notified = self.idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.active_count() == 0 {
                return;
            }
            tokio::select! {
                _ = &mut deadline => return,
                _ = &mut notified => {},
            }
        }
    }
}

impl Drop for ForegroundGuard {
    fn drop(&mut self) {
        if self.0.active.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.idle.notify_waiters();
        }
    }
}
