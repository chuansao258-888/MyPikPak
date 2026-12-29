use std::{collections::HashMap, sync::atomic::Ordering};

use mypikpak_domain::{
    settings::{NotificationKind, TerminalEvent, TerminalSource},
    transfers::{TransferId, TransferState, UploadFolderJobState},
};
use tokio::sync::mpsc;

use crate::transfers::{
    runtime::Runtime,
    views::{TransferEvent, TransferSnapshot, TransferTaskView, TransferUpdate},
};

impl super::core::Engine {
    pub(in crate::transfers) fn snapshot(&self) -> TransferSnapshot {
        // LUP-B17: job files never appear as task rows; the page reads them
        // through the folders views.
        let mut tasks: Vec<TransferTaskView> = self
            .tasks
            .values()
            .filter(|runtime| !self.job_of_task.contains_key(&runtime.task.transfer_id))
            .map(Runtime::view)
            .collect();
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
            .filter(|runtime| !self.job_of_task.contains_key(&runtime.task.transfer_id))
            .filter(|runtime| !is_library_request(runtime))
            .filter_map(|runtime| {
                let kind = match runtime.task.state {
                    TransferState::Completed => NotificationKind::TaskCompleted,
                    TransferState::Failed => NotificationKind::TaskFailed,
                    _ => return None,
                };
                Some(TerminalEvent {
                    task_id: runtime.task.transfer_id.0.clone(),
                    kind,
                    files_done: u32::from(kind == NotificationKind::TaskCompleted),
                    files_failed: u32::from(kind == NotificationKind::TaskFailed),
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
        // LUP-B17: a job file sends no task, removed or terminal event.
        let in_job = match &update {
            TransferUpdate::Task(view) => self.job_of_task.contains_key(&view.transfer_id),
            TransferUpdate::Removed(id) => self.job_of_task.contains_key(id),
        };
        if in_job {
            return;
        }
        if let TransferUpdate::Task(ref view) = update
            && self
                .tasks
                .get(&view.transfer_id)
                .is_some_and(|runtime| !is_library_request(runtime))
            && let Some(event) = record_terminal_transition(
                &mut self.last_notified_terminal,
                &mut self.terminal_revision,
                view,
            )
        {
            crate::shared::terminal::publish(&mut self.terminal_subscribers, &event);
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
        self.broadcast(TransferEvent::Delta {
            session_id,
            revision,
            update,
        });
    }

    /// LUP-B17/B33: the folders event of one flush.
    // reuse-ignore: LUP folders-event emitter; parallels the task emit but carries job views (shared event vocabulary only)
    pub(in crate::transfers) fn emit_folders(
        &mut self,
        changed: Vec<crate::transfers::views::UploadFolderJobView>,
        removed: Vec<String>,
        total: crate::transfers::views::UploadFolderTotalView,
    ) {
        if self.session_stale() {
            self.subscribers.clear();
            return;
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        self.folders_revision += 1;
        self.broadcast(TransferEvent::Folders {
            session_id: current.session_id.clone(),
            revision: self.folders_revision,
            changed,
            removed,
            total,
        });
    }

    /// LUP-B32: one event when the gate has changed for the page.
    // reuse-ignore: LUP pace-event emitter; shares the revision with emit_folders, not the payload
    pub(in crate::transfers) fn emit_pace(&mut self) {
        let pace = self.pace.view();
        if pace == self.pace_sent {
            return;
        }
        // The waiting changes of the jobs go first: they belong to the revision
        // before this event.
        self.flush_folders();
        if self.session_stale() {
            self.subscribers.clear();
            return;
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        self.pace_sent = pace.clone();
        self.folders_revision += 1;
        self.broadcast(TransferEvent::Pace {
            session_id: current.session_id.clone(),
            revision: self.folders_revision,
            pace,
        });
    }

    /// LUP-B10: count progress while the confirm dialog of a large drop is open.
    /// `revision` is unused on the wire; send the current task revision without advancing it.
    // reuse-ignore: LUP scan-progress emitter; distinct payload from the task emit (shared event vocabulary only)
    pub(in crate::transfers) fn emit_folder_scan(
        &mut self,
        grant_id: String,
        files: u64,
        bytes: u64,
        done: bool,
    ) {
        if self.session_stale() {
            self.subscribers.clear();
            return;
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        self.broadcast(TransferEvent::FolderScan {
            session_id: current.session_id.clone(),
            revision: self.revision,
            grant_id,
            files,
            bytes,
            done,
        });
    }

    fn broadcast(&mut self, event: TransferEvent) {
        let Some(current) = self.current.as_ref() else {
            return;
        };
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
            match subscriber.sender.try_send(event.clone()) {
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

    /// LC-70: what quitting and logging out name. A folder job is one
    /// transfer and its files are none.
    // reuse-ignore: stores the count that leaving names; running_file_jobs returns the jobs with a file on its way
    pub(in crate::transfers) fn update_local_count(&self) {
        let singles = self.tasks.values().filter(|runtime| {
            matches!(
                runtime.task.state,
                TransferState::Queued | TransferState::Running | TransferState::Pausing
            ) && !self.job_of_task.contains_key(&runtime.task.transfer_id)
        });
        // A paused job counts while a file of it is still being sent.
        let active = self.active_folder_jobs();
        let jobs = self.folder_jobs.values().filter(|job| {
            job.record.state.feedable()
                || (job.record.state == UploadFolderJobState::Paused
                    && active.contains(&job.record.job_id))
        });
        self.local_count
            .store(singles.count() + jobs.count(), Ordering::Relaxed);
    }

    pub(in crate::transfers) fn update_counts(&self) {
        let queued = self.scheduler.queued_count();
        let active = self.scheduler.active_count();
        self.queued_count.store(queued, Ordering::Relaxed);
        self.active_count.store(active, Ordering::Relaxed);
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
        self.update_local_count();
        // LUP-B28: a running folder job keeps the computer awake, also while
        // the gate is closed.
        let job_running = self
            .folder_jobs
            .values()
            .any(|job| job.record.state.feedable());
        self.busy.store(
            queued.saturating_add(active) > 0 || job_running,
            Ordering::Relaxed,
        );
        self.power.set_active(has_running || job_running);
    }
}

fn is_library_request(runtime: &Runtime) -> bool {
    let request_id = runtime
        .upload
        .as_ref()
        .map_or(runtime.task.request_id.as_str(), |upload| {
            upload.request_id.as_str()
        });
    request_id.starts_with(crate::library::LIBRARY_REQUEST_PREFIX)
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
                files_done: u32::from(kind == NotificationKind::TaskCompleted),
                files_failed: u32::from(kind == NotificationKind::TaskFailed),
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
