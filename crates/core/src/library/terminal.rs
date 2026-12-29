use std::sync::Mutex;

use mypikpak_domain::settings::{NotificationKind, TerminalEvent, TerminalSource};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

#[derive(Default)]
pub struct TerminalReports {
    state: Mutex<ReportState>,
}

#[derive(Default)]
struct ReportState {
    revision: u64,
    subscribers: Vec<UnboundedSender<TerminalEvent>>,
}

impl TerminalReports {
    pub fn subscribe(&self) -> UnboundedReceiver<TerminalEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        crate::shared::sync::lock(&self.state)
            .subscribers
            .push(sender);
        receiver
    }

    pub(super) fn report(&self, source: TerminalSource) {
        let (files_done, files_failed) = match source {
            TerminalSource::LibraryWrite { written, failed } => (written, failed),
            TerminalSource::LibrarySubtitle { found, failed, .. } => (found, failed),
            _ => return,
        };
        let mut state = crate::shared::sync::lock(&self.state);
        state.revision += 1;
        let event = TerminalEvent {
            task_id: format!("library-report:{}", state.revision),
            revision: state.revision,
            files_done,
            files_failed,
            kind: if files_failed > 0 {
                NotificationKind::TaskFailed
            } else {
                NotificationKind::TaskCompleted
            },
            source,
        };
        crate::shared::terminal::publish(&mut state.subscribers, &event);
    }
}
