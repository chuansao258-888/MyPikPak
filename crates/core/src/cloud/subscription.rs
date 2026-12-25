//! LC-38: bounded per-subscriber snapshot buffer that keeps the newest frame.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use tokio::sync::watch;

use crate::cloud::{state::SUBSCRIPTION_BUFFER, views::CloudEvent};
use crate::shared::sync::lock;

pub struct CloudSubscription {
    queue: Arc<Mutex<VecDeque<CloudEvent>>>,
    wake: watch::Receiver<u64>,
}

impl CloudSubscription {
    pub async fn next_event(&mut self) -> Option<CloudEvent> {
        loop {
            {
                let mut queue = lock(&self.queue);
                if let Some(event) = queue.pop_front() {
                    return Some(event);
                }
            }
            if self.wake.changed().await.is_err() {
                let mut queue = lock(&self.queue);
                return queue.pop_front();
            }
        }
    }
}

pub(in crate::cloud) struct CloudSnapshotQueue {
    queue: Arc<Mutex<VecDeque<CloudEvent>>>,
    wake: watch::Sender<u64>,
}

impl CloudSnapshotQueue {
    pub(in crate::cloud) fn new() -> (Self, CloudSubscription) {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let (wake, receiver) = watch::channel(0u64);
        (
            Self {
                queue: Arc::clone(&queue),
                wake,
            },
            CloudSubscription {
                queue,
                wake: receiver,
            },
        )
    }

    /// Returns false when the receiver is gone. A full buffer drops its oldest
    /// frame so the newest snapshot is always kept.
    pub(in crate::cloud) fn enqueue_snapshot(&self, event: CloudEvent) -> bool {
        {
            let mut queue = lock(&self.queue);
            if queue.len() >= SUBSCRIPTION_BUFFER {
                queue.pop_front();
            }
            queue.push_back(event);
        }
        let next = self.wake.borrow().wrapping_add(1);
        self.wake.send(next).is_ok()
    }
}
