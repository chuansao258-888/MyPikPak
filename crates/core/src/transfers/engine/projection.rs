use std::{collections::HashMap, sync::atomic::Ordering};

use mypikpak_domain::{
    settings::{NotificationKind, TerminalEvent, TerminalSource},
    transfers::{TransferId, TransferState},
};
use tokio::sync::mpsc;

use crate::transfers::{
    runtime::Runtime,
    views::{TransferEvent, TransferSnapshot, TransferTaskView, TransferUpdate},
};

impl super::core::Engine {
    pub(in crate::transfers) fn snapshot(&self) -> TransferSnapshot {
        let mut tasks: Vec<TransferTaskView> = self.tasks.values().map(Runtime::view).collect();
        tasks.sort_by(|a, b| a.transfer_id.0.cmp(&b.transfer_id.0));
        TransferSnapshot {
            session_id: self
                .current
                .as_ref()
                .map(|current| current.session_id.clone())
                .unwrap_or_default(),
            revision: self.revision,
            tasks,
        }
    }

    pub(in crate::transfers) fn observe_terminal(
        &mut self,
    ) -> (Vec<TerminalEvent>, mpsc::UnboundedReceiver<TerminalEvent>) {
        let baseline = self
            .tasks
            .values()
            .filter_map(|runtime| {
                let kind = match runtime.task.state {
                    TransferState::Completed => NotificationKind::TaskCompleted,
                    TransferState::Failed => NotificationKind::TaskFailed,
                    _ => return None,
                };
                Some(TerminalEvent {
                    task_id: runtime.task.transfer_id.0.clone(),
                    kind,
                    revision: self.terminal_revision,
                    source: if runtime.upload.is_some() {
                        TerminalSource::Upload
                    } else {
                        TerminalSource::Download
                    },
                })
            })
            .collect();
        let (tx, rx) = mpsc::unbounded_channel();
        self.terminal_subscribers.push(tx);
        (baseline, rx)
    }

    pub(in crate::transfers) fn emit(&mut self, update: TransferUpdate) {
        if let TransferUpdate::Task(ref view) = update
            && let Some(event) = record_terminal_transition(
                &mut self.last_notified_terminal,
                &mut self.terminal_revision,
                view,
            )
        {
            self.terminal_subscribers
                .retain(|sender| sender.send(event.clone()).is_ok());
        }
        if self.session_stale() {
            self.subscribers.clear();
            return;
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        self.revision += 1;
        let session_id = current.session_id.clone();
        let revision = self.revision;
        self.subscribers.retain_mut(|subscriber| {
            if subscriber.resync_pending {
                match subscriber.sender.try_send(TransferEvent::ResyncRequired {
                    session_id: session_id.clone(),
                    revision,
                }) {
                    Ok(()) => subscriber.resync_pending = false,
                    Err(mpsc::error::TrySendError::Full(_)) => return true,
                    Err(mpsc::error::TrySendError::Closed(_)) => return false,
                }
            }
            // Keep room for the overflow marker even if this is the last event
            // emitted before the subscriber drains its backlog.
            if subscriber.sender.capacity() == 1 {
                return subscriber
                    .sender
                    .try_send(TransferEvent::ResyncRequired {
                        session_id: session_id.clone(),
                        revision,
                    })
                    .is_ok();
            }
            match subscriber.sender.try_send(TransferEvent::Delta {
                session_id: session_id.clone(),
                revision,
                update: update.clone(),
            }) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    subscriber.resync_pending = true;
                    let _ = subscriber.sender.try_send(TransferEvent::ResyncRequired {
                        session_id: session_id.clone(),
                        revision,
                    });
                    true
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        });
    }

    pub(in crate::transfers) fn update_counts(&self) {
        self.queued_count
            .store(self.scheduler.queued_count(), Ordering::Relaxed);
        self.active_count
            .store(self.scheduler.active_count(), Ordering::Relaxed);
        let mut has_running = false;
        let mut upload_queued = 0_usize;
        let mut upload_active = 0_usize;
        for runtime in self.tasks.values() {
            if runtime.task.state == TransferState::Running {
                has_running = true;
            }
            if runtime.upload.is_some() {
                match runtime.task.state {
                    TransferState::Queued => upload_queued = upload_queued.saturating_add(1),
                    TransferState::Running | TransferState::Pausing => {
                        upload_active = upload_active.saturating_add(1);
                    }
                    _ => {}
                }
            }
        }
        crate::transfers::upload::diag::set_upload_open_counts(upload_queued, upload_active);
        self.power.set_active(has_running);
    }
}

pub(in crate::transfers) fn record_terminal_transition(
    last_notified: &mut HashMap<TransferId, TransferState>,
    terminal_revision: &mut u64,
    view: &TransferTaskView,
) -> Option<TerminalEvent> {
    match view.state {
        TransferState::Completed | TransferState::Failed => {
            if last_notified.get(&view.transfer_id) == Some(&view.state) {
                return None;
            }
            last_notified.insert(view.transfer_id.clone(), view.state);
            *terminal_revision += 1;
            let kind = if view.state == TransferState::Completed {
                NotificationKind::TaskCompleted
            } else {
                NotificationKind::TaskFailed
            };
            Some(TerminalEvent {
                task_id: view.transfer_id.0.clone(),
                kind,
                revision: *terminal_revision,
                source: if view.upload.is_some() {
                    TerminalSource::Upload
                } else {
                    TerminalSource::Download
                },
            })
        }
        _ => {
            last_notified.remove(&view.transfer_id);
            None
        }
    }
}

#[cfg(test)]
mod terminal_tests {
    use std::collections::HashMap;

    use mypikpak_domain::{
        drive::{EntryCategory, EntryId},
        settings::NotificationKind,
        transfers::{TransferId, TransferState},
    };

    use super::{TransferTaskView, record_terminal_transition};

    fn task_view(state: TransferState) -> TransferTaskView {
        TransferTaskView {
            transfer_id: TransferId("t-1".into()),
            upload: None,
            source_entry_id: EntryId("e-1".into()),
            name: "sample".into(),
            category: EntryCategory::Other,
            transferred_bytes: 0,
            total_bytes: Some(10),
            speed_bytes_per_sec: None,
            state,
            destination_label: "Downloads".into(),
            completed_at_ms: None,
            can_delete_local_file: false,
            error_code: None,
        }
    }

    #[test]
    fn repeated_completed_emits_once_and_retry_to_completed_emits_twice() {
        let mut last = HashMap::new();
        let mut rev = 0;

        let first =
            record_terminal_transition(&mut last, &mut rev, &task_view(TransferState::Completed));
        let second =
            record_terminal_transition(&mut last, &mut rev, &task_view(TransferState::Completed));
        assert_eq!(first.unwrap().kind, NotificationKind::TaskCompleted);
        assert!(second.is_none());

        let failed =
            record_terminal_transition(&mut last, &mut rev, &task_view(TransferState::Failed));
        let retried =
            record_terminal_transition(&mut last, &mut rev, &task_view(TransferState::Queued));
        let completed =
            record_terminal_transition(&mut last, &mut rev, &task_view(TransferState::Completed));
        assert_eq!(failed.unwrap().kind, NotificationKind::TaskFailed);
        assert!(retried.is_none());
        assert_eq!(completed.unwrap().kind, NotificationKind::TaskCompleted);
    }
}
