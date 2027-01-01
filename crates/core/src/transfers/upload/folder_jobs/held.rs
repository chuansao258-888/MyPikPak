//! CLI-R16: a look at the queue starts nothing.

use mypikpak_domain::transfers::UploadFolderJobState;

use crate::transfers::engine::core::Engine;

impl Engine {
    /// The jobs that would go on by themselves wait, in memory only: their rows
    /// stay as they are, so the next normal start takes them up as always.
    pub(super) fn hold_restored_jobs(&mut self) {
        for job in self.folder_jobs.values_mut() {
            if job.record.state.feedable() || job.waits_for_tomorrow() {
                job.held = Some((job.record.state, job.record.reason.take()));
                job.record.state = UploadFolderJobState::Paused;
            }
        }
    }

    /// `false` lets the held jobs go on as they do after a normal start.
    // reuse-ignore: releases existing in-memory jobs; restore_folder_jobs loads jobs and tasks from storage.
    pub(in crate::transfers) async fn set_hold_restored(&mut self, hold: bool) {
        self.hold_restored = hold;
        if hold {
            return;
        }
        let held: Vec<String> = self
            .folder_jobs
            .values()
            .filter(|job| job.held.is_some())
            .map(|job| job.record.job_id.clone())
            .collect();
        for job_id in held {
            let Some(job) = self.folder_jobs.get_mut(&job_id) else {
                continue;
            };
            let Some((state, reason)) = job.held.take() else {
                continue;
            };
            job.record.state = state;
            job.record.reason = reason;
            if state.feedable() {
                for (id, owner) in &self.job_of_task {
                    if owner == &job_id {
                        self.scheduler.enqueue_kind(
                            id.clone(),
                            crate::transfers::scheduler::TransferKind::Upload,
                        );
                    }
                }
            }
            if state == UploadFolderJobState::Counting {
                self.spawn_folder_count(job_id.clone());
            }
            self.mark_job_dirty(&job_id);
        }
        self.flush_folders();
        self.handle_pace_change().await;
    }
}
