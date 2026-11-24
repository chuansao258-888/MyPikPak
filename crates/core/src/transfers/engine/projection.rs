use mypikpak_domain::transfers::TransferState;
use std::sync::atomic::Ordering;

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

    pub(in crate::transfers) fn emit(&mut self, update: TransferUpdate) {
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
        let has_running = self
            .tasks
            .values()
            .any(|runtime| runtime.task.state == TransferState::Running);
        self.power.set_active(has_running);
    }
}
