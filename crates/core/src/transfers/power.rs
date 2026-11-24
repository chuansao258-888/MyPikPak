use tokio::sync::watch;

#[derive(Clone)]
pub struct PowerSignal {
    sender: watch::Sender<bool>,
}

impl PowerSignal {
    pub fn new() -> (Self, watch::Receiver<bool>) {
        let (sender, receiver) = watch::channel(false);
        (Self { sender }, receiver)
    }

    pub fn set_active(&self, active: bool) {
        self.sender.send_if_modified(|current| {
            if *current != active {
                *current = active;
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
