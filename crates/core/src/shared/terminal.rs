use mypikpak_domain::settings::TerminalEvent;
use tokio::sync::mpsc::UnboundedSender;

pub fn publish(subscribers: &mut Vec<UnboundedSender<TerminalEvent>>, event: &TerminalEvent) {
    subscribers.retain(|sender| sender.send(event.clone()).is_ok());
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::settings::{NotificationKind, TerminalSource};

    #[test]
    fn lc104_a_closed_subscriber_is_dropped() {
        let (closed_tx, closed_rx) = tokio::sync::mpsc::unbounded_channel();
        let (open_tx, mut open_rx) = tokio::sync::mpsc::unbounded_channel();
        drop(closed_rx);
        let mut subscribers = vec![closed_tx, open_tx];
        let event = TerminalEvent {
            task_id: "t-1".into(),
            kind: NotificationKind::TaskCompleted,
            revision: 1,
            source: TerminalSource::Cloud,
            files_done: 1,
            files_failed: 0,
        };
        publish(&mut subscribers, &event);
        assert_eq!(subscribers.len(), 1);
        assert_eq!(open_rx.try_recv().ok(), Some(event));
    }
}
