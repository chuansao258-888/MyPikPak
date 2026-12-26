use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use mypikpak_core::transfers::ports::{Clock, TransferFuture};
use tokio::sync::oneshot;

pub struct TestClock {
    now: AtomicU64,
    unix_offset: AtomicU64,
    auto: bool,
    waiters: Mutex<Vec<(u64, oneshot::Sender<()>)>>,
}

impl TestClock {
    pub fn auto() -> Arc<Self> {
        Arc::new(Self {
            now: AtomicU64::new(1_700_000_000_000),
            unix_offset: AtomicU64::new(0),
            auto: true,
            waiters: Mutex::default(),
        })
    }

    pub fn manual() -> Arc<Self> {
        Self::manual_at(1_700_000_000_000)
    }

    pub fn manual_at(now_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            now: AtomicU64::new(now_ms),
            unix_offset: AtomicU64::new(0),
            auto: false,
            waiters: Mutex::default(),
        })
    }

    pub fn advance(&self, ms: u64) {
        self.advance_to(self.now_ms() + ms);
    }

    pub fn advance_unix(&self, ms: u64) {
        self.unix_offset.fetch_add(ms, Relaxed);
    }

    pub fn advance_without_waking(&self, ms: u64) {
        self.now.fetch_add(ms, Relaxed);
    }

    pub fn advance_to(&self, deadline_ms: u64) {
        self.now.fetch_max(deadline_ms, Relaxed);
        let mut waiters = self.waiters.lock().unwrap();
        let mut keep = Vec::new();
        for (deadline, sender) in waiters.drain(..) {
            if deadline <= deadline_ms {
                let _ = sender.send(());
            } else {
                keep.push((deadline, sender));
            }
        }
        *waiters = keep;
    }

    pub fn waiter_count(&self) -> usize {
        self.waiters.lock().unwrap().len()
    }
}

impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        self.now.load(Relaxed)
    }

    fn unix_ms(&self) -> u64 {
        self.now
            .load(Relaxed)
            .saturating_add(self.unix_offset.load(Relaxed))
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> TransferFuture<'a, ()> {
        if self.auto || deadline_ms <= self.now_ms() {
            self.now.fetch_max(deadline_ms, Relaxed);
            return Box::pin(std::future::ready(Ok(())));
        }
        let (sender, receiver) = oneshot::channel();
        self.waiters.lock().unwrap().push((deadline_ms, sender));
        Box::pin(async move {
            let _ = receiver.await;
            Ok(())
        })
    }
}
