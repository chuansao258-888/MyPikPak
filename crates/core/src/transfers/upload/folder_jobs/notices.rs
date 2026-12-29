use std::collections::HashMap;

use mypikpak_domain::{
    settings::{NotificationKind, TerminalEvent, TerminalSource},
    transfers::UploadFolderJobState,
};

use crate::transfers::engine::core::Engine;

impl Engine {
    /// LUPB4-1: a drop whose jobs had already ended before restart is not reported again.
    pub(super) fn seed_restored_drops(&mut self) {
        let mut ended_by_request: HashMap<String, bool> = HashMap::new();
        for job in self.folder_jobs.values() {
            let ended = job.record.state == UploadFolderJobState::Done
                || job.record.reason.as_deref() == Some("target_parent_deleted");
            *ended_by_request
                .entry(job.record.request_id.clone())
                .or_insert(true) &= ended;
        }
        for (request_id, all_ended) in ended_by_request {
            if all_ended {
                self.drop_notified.insert(request_id);
            }
        }
    }

    pub(super) fn reset_drop_wait_notice(&mut self, job_id: &str) {
        if let Some(job) = self.folder_jobs.get(job_id) {
            self.drop_wait_notified.remove(&job.record.request_id);
        }
    }

    pub(super) fn remember_removed_job(&mut self, job_id: &str) {
        let Some(job) = self.folder_jobs.get(job_id) else {
            return;
        };
        if job.files_failed > 0 && !self.drop_notified.contains(&job.record.request_id) {
            self.removed_drop_failures
                .insert(job.record.request_id.clone());
        }
    }

    /// LUPB2-20: a drop is reported once when none of its jobs can go on, and
    /// once per waiting when all that is left has stopped and waits for the user.
    // reuse-ignore: aggregates states and failures across a drop; the task terminal projection has no drop data
    pub(super) fn maybe_notify_drop(&mut self, job_id: &str) {
        let Some(job) = self.folder_jobs.get(job_id) else {
            return;
        };
        if job.record.state.feedable() {
            return;
        }
        let request_id = job.record.request_id.clone();
        if self.drop_notified.contains(&request_id) {
            return;
        }
        let active = self.active_folder_jobs();
        let mut terminal = true;
        let mut waiting = true;
        let mut any_ended = false;
        let mut files_done = 0_u32;
        let mut files_failed = 0_u32;
        let mut failed = self.removed_drop_failures.contains(&request_id);
        for job in self
            .folder_jobs
            .values()
            .filter(|job| job.record.request_id == request_id)
        {
            files_done =
                files_done.saturating_add(u32::try_from(job.record.files_done).unwrap_or(u32::MAX));
            files_failed =
                files_failed.saturating_add(u32::try_from(job.files_failed).unwrap_or(u32::MAX));
            let cannot_resume = job.record.reason.as_deref() == Some("target_parent_deleted");
            let done = job.record.state == UploadFolderJobState::Done;
            any_ended |= done || cannot_resume;
            failed |= cannot_resume || job.files_failed > 0;
            let ended = done
                || cannot_resume
                || job.open_tasks == 0 && job.record.reason.as_deref() == Some("cancelled");
            terminal &= ended;
            waiting &= ended
                || (job.record.state == UploadFolderJobState::Stopped
                    && !job.waits_for_tomorrow()
                    && !active.contains(&job.record.job_id));
        }
        if !terminal && (!waiting || !self.drop_wait_notified.insert(request_id.clone())) {
            return;
        }
        if terminal {
            self.drop_notified.insert(request_id.clone());
            self.drop_wait_notified.remove(&request_id);
            self.removed_drop_failures.remove(&request_id);
            if !any_ended {
                return;
            }
        }
        if files_done == 0 && files_failed == 0 {
            if failed || !terminal {
                files_failed = 1;
            } else {
                files_done = 1;
            }
        }
        self.terminal_revision += 1;
        let event = TerminalEvent {
            task_id: request_id,
            kind: if failed || !terminal {
                NotificationKind::TaskFailed
            } else {
                NotificationKind::TaskCompleted
            },
            files_done,
            files_failed,
            revision: self.terminal_revision,
            source: TerminalSource::Upload,
        };
        crate::shared::terminal::publish(&mut self.terminal_subscribers, &event);
    }
}
