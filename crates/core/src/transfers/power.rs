use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::watch;

#[derive(Clone)]
pub struct PowerSignal {
    sender: watch::Sender<bool>,
    enabled: Arc<AtomicBool>,
    raw_active: Arc<AtomicBool>,
}

impl PowerSignal {
    pub fn new() -> (Self, watch::Receiver<bool>) {
        let (sender, receiver) = watch::channel(false);
        (
            Self {
                sender,
                enabled: Arc::new(AtomicBool::new(true)),
                raw_active: Arc::new(AtomicBool::new(false)),
            },
            receiver,
        )
    }

    pub fn set_active(&self, active: bool) {
        self.raw_active.store(active, Ordering::Relaxed);
        self.publish();
    }

    /// Enables or disables the prevent-sleep signal. When disabled (`false`),
    /// the watch output is always `false` regardless of active transfers.
    pub fn set_prevent_sleep(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.publish();
    }

    fn publish(&self) {
        self.sender.send_if_modified(|current| {
            let effective =
                self.raw_active.load(Ordering::Acquire) && self.enabled.load(Ordering::Acquire);
            if *current != effective {
                *current = effective;
                true
            } else {
                false
            }
        });
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.sender.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::PowerSignal;

    #[tokio::test]
    async fn deduplicates_repeated_values_and_tracks_changes() {
        let (signal, mut rx) = PowerSignal::new();
        assert!(!*rx.borrow_and_update());

        signal.set_active(false);
        assert!(!rx.has_changed().unwrap());

        signal.set_active(true);
        assert!(rx.has_changed().unwrap());
        assert!(*rx.borrow_and_update());

        signal.set_active(true);
        assert!(!rx.has_changed().unwrap());

        signal.set_active(false);
        assert!(rx.has_changed().unwrap());
        assert!(!*rx.borrow_and_update());
    }

    #[test]
    fn value_set_before_first_subscription_is_preserved() {
        let (signal, initial_rx) = PowerSignal::new();
        drop(initial_rx);

        signal.set_active(true);

        let mut rx = signal.subscribe();
        assert!(*rx.borrow_and_update());
    }
}
