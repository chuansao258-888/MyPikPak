//! Ordered state transitions for folder-level controls.

use mypikpak_domain::{
    error::DomainError,
    transfers::{TransferId, TransferState, UploadFolderJobState},
};

use crate::transfers::{
    engine::core::Engine, ports::FolderFileRemoval, store_call::store_call,
    upload::cleanup::cleanup_marker, views::FolderControlAction,
};

impl Engine {
    /// LUP-B1A/B15: stop a job with a stable reason; running files end,
    /// queued files stay queued and are not fed.
    // reuse-ignore: stops a job with a reason; distinct from the check handler (shared vocabulary only)
    pub(in crate::transfers) async fn stop_job(&mut self, job_id: &str, reason: &str) {
        let reason = normalize_job_reason(match reason {
            "drive_not_found" | "destination_unavailable" => "target_deleted",
            "upload_limit_exceeded" => "folder_too_large",
            other => other,
        });
        let existed = self.folder_jobs.contains_key(job_id);
        let was_stopped = self
            .folder_jobs
            .get(job_id)
            .is_some_and(|job| job.record.state == UploadFolderJobState::Stopped);
        let stored_reason = if self
            .set_job_state(job_id, UploadFolderJobState::Stopped, Some(reason.clone()))
            .await
            .is_err()
        {
            if let Some(job) = self.folder_jobs.get_mut(job_id) {
                job.record.state = UploadFolderJobState::Stopped;
                job.record.reason = Some("storage_failed".into());
                job.held = None;
            }
            self.park_job_tasks(job_id);
            self.invalidate_folder_runs(job_id);
            "storage_failed".to_owned()
        } else {
            reason
        };
        if existed && !was_stopped {
            crate::transfers::upload::diag::record_folder_stopped(&stored_reason);
        }
        self.mark_job_dirty(job_id);
        self.maybe_notify_drop(job_id);
    }

    /// LUP-B16: job control in the same frame. Pause lets running files end;
    /// cancel removes waiting files and cleans half-sent ones (TRF-U01);
    /// resume of a `target_deleted` job recreates the folder (LUP-B1A).
    // reuse-ignore: job control actor handler; distinct from the folders flush it calls (shared vocabulary only)
    pub(in crate::transfers) async fn handle_control_folders(
        &mut self,
        action: FolderControlAction,
        job_ids: Vec<String>,
    ) -> Result<(), DomainError> {
        let reopened = matches!(
            action,
            FolderControlAction::Resume | FolderControlAction::RetryFailed
        );
        if reopened {
            // LUP-B25: 「继续」 lets one file go as a test at once.
            self.pace.reopen();
        }
        let targets: Vec<String> = if job_ids.is_empty() {
            // F10: empty ids act on the wire §9 state filters, not on all.
            let mut all: Vec<_> = self
                .folder_jobs
                .values()
                .filter(|job| match action {
                    FolderControlAction::Cancel => job.record.state != UploadFolderJobState::Done,
                    FolderControlAction::Remove => {
                        job.record.state == UploadFolderJobState::Done && job.files_failed == 0
                    }
                    _ => true,
                })
                .map(|job| job.record.clone())
                .collect();
            all.sort_by_key(|job| (job.created_at, job.position, job.job_id.clone()));
            all.into_iter().map(|job| job.job_id).collect()
        } else {
            job_ids
        };
        for job_id in targets {
            let Some(job) = self.folder_jobs.get(&job_id) else {
                continue;
            };
            let (state, held) = (job.record.state, job.held.is_some());
            if matches!(
                job.record.reason.as_deref(),
                Some("target_parent_deleted" | "cancelled")
            ) && action != FolderControlAction::Cancel
            {
                continue;
            }
            match action {
                FolderControlAction::Pause => {
                    // CLI-R16: a held job is paused in memory only, this pause stays.
                    if !held
                        && !matches!(
                            state,
                            UploadFolderJobState::Counting | UploadFolderJobState::Running
                        )
                    {
                        continue;
                    }
                    self.set_job_state(&job_id, UploadFolderJobState::Paused, None)
                        .await?;
                }
                FolderControlAction::Resume => {
                    if state == UploadFolderJobState::Stopped {
                        match self.folder_jobs[&job_id].record.reason.as_deref() {
                            // LUP-B1A/F11a: the parent is gone too, only cancel is left.
                            Some("target_parent_deleted") => continue,
                            Some("folder_too_large") => {
                                self.reset_drop_wait_notice(&job_id);
                                self.spawn_folder_count(job_id.clone());
                                continue;
                            }
                            Some("target_deleted") => {
                                self.reset_drop_wait_notice(&job_id);
                                self.spawn_job_recreation(&job_id);
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if matches!(
                        state,
                        UploadFolderJobState::Paused | UploadFolderJobState::Stopped
                    ) {
                        self.resume_folder_job(&job_id).await?;
                    }
                }
                FolderControlAction::RetryFailed => {
                    if matches!(
                        self.folder_jobs[&job_id].record.reason.as_deref(),
                        Some("folder_too_large" | "target_deleted")
                    ) {
                        continue;
                    }
                    // Results that could not be stored go first: a failed one is marked with the others.
                    if self.persist_unsettled_job_files(&job_id).await.is_err() {
                        self.stop_job(&job_id, "storage_failed").await;
                        continue;
                    }
                    let account = self.folder_jobs[&job_id].record.account.clone();
                    let marked = self
                        .write_folder_store({
                            let job_id = job_id.clone();
                            move |store| store.mark_upload_folder_retry(&account, &job_id)
                        })
                        .await;
                    match marked {
                        Ok(true) => {
                            // LUPB3-1: a reader or checker that began before the marks knows nothing of them.
                            self.invalidate_folder_runs(&job_id);
                            self.reset_drop_wait_notice(&job_id);
                            if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                                job.record.state = UploadFolderJobState::Running;
                                job.record.reason = None;
                                job.record.completed_at = None;
                                job.listings.clear();
                                job.files_failed = 0;
                                job.failure_streak = 0;
                                job.walk_done = false;
                                job.held = None;
                            }
                            if self.resume_job_tasks(&job_id).await.is_err() {
                                self.stop_job(&job_id, "storage_failed").await;
                            }
                        }
                        Ok(false) => {}
                        Err(_) => self.stop_job(&job_id, "storage_failed").await,
                    }
                }
                FolderControlAction::Cancel | FolderControlAction::Remove => {
                    if action == FolderControlAction::Remove && state != UploadFolderJobState::Done
                    {
                        continue;
                    }
                    self.cancel_job(&job_id).await?;
                }
            }
            self.mark_job_dirty(&job_id);
        }
        // The user action flushes in the same frame, not on the 500 ms timer.
        self.flush_folders();
        if reopened {
            self.emit_pace();
        }
        self.update_counts();
        if action == FolderControlAction::RetryFailed {
            let _ = self
                .commands
                .send(crate::transfers::engine::core::EngineCommand::JobFileFailed);
        } else {
            self.after_job_file().await;
        }
        Ok(())
    }

    /// F8: only the state columns of the job row are written.
    // reuse-ignore: moved from settle.rs; this is the single actor job-state writer
    pub(in crate::transfers) async fn set_job_state(
        &mut self,
        job_id: &str,
        state: UploadFolderJobState,
        reason: Option<String>,
    ) -> Result<(), DomainError> {
        let Some(job) = self.folder_jobs.get(job_id) else {
            return Ok(());
        };
        let completed_at = if state == UploadFolderJobState::Done {
            Some(self.clock.unix_ms())
        } else {
            None
        };
        let account = job.record.account.clone();
        self.write_folder_store({
            let job_id = job_id.to_owned();
            let reason = reason.clone();
            move |store| {
                store.set_upload_folder_job_state(
                    &account,
                    &job_id,
                    state,
                    reason.as_deref(),
                    completed_at,
                )
            }
        })
        .await?;
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.record.state = state;
            job.record.reason = reason;
            job.record.completed_at = completed_at;
            job.held = None;
        }
        if !state.feedable() {
            self.park_job_tasks(job_id);
            self.invalidate_folder_runs(job_id);
        }
        self.mark_job_dirty(job_id);
        Ok(())
    }

    pub(super) fn park_job_tasks(&mut self, job_id: &str) {
        for (id, _) in self.job_of_task.iter().filter(|(_, job)| *job == job_id) {
            self.scheduler.remove_queued(id);
            // LUP-B28: a running file that waits for its pass ends at once;
            // what is already sent goes on (LUP-B16).
            if let Some(file) = self.tasks.get(id).and_then(|task| task.upload.as_ref()) {
                self.pace.cancel(&file.operation);
            }
        }
        // Pause and stop end the sending at once; a resume starts anew.
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.sent_at = None;
        }
    }

    /// LUP-B22 to B25: the gate has moved. A full drive and a used up quota
    /// stop every job; the daily number stops them until the next test. The
    /// page gets the new state, and what may go on does.
    // reuse-ignore: applies a move of the gate to all jobs; handle_control_folders applies the user's action
    pub(in crate::transfers) async fn handle_pace_change(&mut self) {
        if self.current.is_none() || self.session_stale() {
            return;
        }
        let stop = self.pace.job_stop();
        let waiting = !self.pace.closed();
        let jobs: Vec<String> = self
            .folder_jobs
            .values()
            .filter(|job| match stop {
                Some(_) => job.record.state.feedable(),
                None => waiting && job.waits_for_tomorrow(),
            })
            .map(|job| job.record.job_id.clone())
            .collect();
        for job_id in jobs {
            match stop {
                Some(reason) => self.stop_job(&job_id, reason).await,
                None => {
                    // A store that fails has stopped the job with its reason.
                    let _ = self.resume_folder_job(&job_id).await;
                }
            }
        }
        self.emit_pace();
        self.update_counts();
        self.after_job_file().await;
    }

    async fn persist_unsettled_job_files(&mut self, job_id: &str) -> Result<(), DomainError> {
        let pending: Vec<_> = self
            .job_of_task
            .iter()
            .filter(|(_, owner)| *owner == job_id)
            .filter_map(|(id, _)| self.tasks.get(id)?.unsettled_upload.clone())
            .collect();
        for next in pending {
            let id = next.transfer_id.clone();
            let failed = next.state == TransferState::Failed;
            self.save_upload(next).await?;
            if failed {
                self.end_job_task(job_id, &id);
            } else if let Some(runtime) = self.tasks.get_mut(&id) {
                runtime.unsettled_upload = None;
            }
        }
        let Some(job) = self.folder_jobs.get(job_id) else {
            return Ok(());
        };
        let account = job.record.account.clone();
        let failed = store_call(&self.store, {
            let job_id = job_id.to_owned();
            move |store| store.count_upload_folder_failures(&account, &job_id)
        })
        .await?;
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.files_failed = failed;
        }
        Ok(())
    }

    async fn resume_job_tasks(&mut self, job_id: &str) -> Result<(), DomainError> {
        let ids: Vec<TransferId> = self
            .job_of_task
            .iter()
            .filter(|(_, job)| *job == job_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let Some(mut next) = self
                .tasks
                .get(&id)
                .and_then(|runtime| runtime.upload.clone())
            else {
                continue;
            };
            if !matches!(next.state, TransferState::Paused | TransferState::Queued) {
                continue;
            }
            if next.state == TransferState::Paused {
                next.state = TransferState::Queued;
                next.error = None;
                self.save_upload(next).await?;
            }
            if let Some(runtime) = self.tasks.get_mut(&id) {
                runtime.auto_retries = 0;
            }
            self.scheduler
                .enqueue_kind(id, crate::transfers::scheduler::TransferKind::Upload);
        }
        Ok(())
    }

    /// Cancel/remove: waiting rows go at once, running files get the stop
    /// signal and settle Removed (server cleanup through TRF-U01), the job
    /// row is deleted when no task is left.
    // reuse-ignore: cancels a job (waiting rows go, running settle Removed); parallels control_upload for normal files (distinct path)
    pub(super) async fn cancel_job(&mut self, job_id: &str) -> Result<(), DomainError> {
        self.set_job_state(
            job_id,
            UploadFolderJobState::Stopped,
            Some("cancelled".into()),
        )
        .await?;
        let ids: Vec<TransferId> = self
            .job_of_task
            .iter()
            .filter(|(_, job)| *job == job_id)
            .map(|(id, _)| id.clone())
            .collect();
        let mut running = false;
        let mut waiting = Vec::new();
        for id in ids {
            let Some(runtime) = self.tasks.get_mut(&id) else {
                continue;
            };
            match runtime.task.state {
                TransferState::Queued | TransferState::Paused => {
                    let Some(mut record) = runtime.upload.clone() else {
                        continue;
                    };
                    let previous = record.state;
                    record.state = TransferState::Removed;
                    let cleanup = cleanup_marker(self.upload.as_ref(), &record);
                    waiting.push(FolderFileRemoval {
                        record,
                        previous,
                        cleanup,
                    });
                }
                TransferState::Running | TransferState::Pausing => {
                    runtime.cancel_pending = true;
                    if let Some(stop) = &runtime.stop {
                        let _ = stop.try_send(());
                    }
                    running = true;
                }
                _ => {}
            }
        }
        if !waiting.is_empty() {
            self.write_folder_store({
                let waiting = waiting.clone();
                move |store| store.remove_upload_folder_waiting(&waiting)
            })
            .await?;
            for file in waiting {
                if let Some(cleanup) = file.cleanup {
                    self.spawn_upload_cleanup(cleanup);
                }
                self.end_job_task(job_id, &file.record.transfer_id);
            }
        }
        if running {
            Ok(())
        } else {
            self.remove_cancelled_job(job_id).await
        }
    }

    pub(super) async fn remove_cancelled_job(&mut self, job_id: &str) -> Result<(), DomainError> {
        let Some(account) = self
            .folder_jobs
            .get(job_id)
            .map(|job| job.record.account.clone())
        else {
            return Ok(());
        };
        let removed = self
            .write_folder_store({
                let job_id = job_id.to_string();
                move |store| store.remove_upload_folder_job(&account, &job_id)
            })
            .await;
        removed?;
        self.maybe_notify_drop(job_id);
        self.remember_removed_job(job_id);
        self.folder_jobs.remove(job_id);
        self.folders_removed.push(job_id.to_string());
        Ok(())
    }

    pub(super) async fn resume_folder_job(&mut self, job_id: &str) -> Result<(), DomainError> {
        let next = if self.folder_jobs[job_id].record.files_total.is_none() {
            UploadFolderJobState::Counting
        } else {
            UploadFolderJobState::Running
        };
        self.persist_unsettled_job_files(job_id).await?;
        self.set_job_state(job_id, next, None).await?;
        self.reset_drop_wait_notice(job_id);
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.failure_streak = 0;
        }
        if let Err(error) = self.resume_job_tasks(job_id).await {
            self.stop_job(job_id, "storage_failed").await;
            return Err(error);
        }
        if next == UploadFolderJobState::Counting {
            self.spawn_folder_count(job_id.to_owned());
        }
        Ok(())
    }
}
/// F17: a job reason is one of the wire §9 codes; anything else becomes a
/// failure-limit code with its stable code.
fn normalize_job_reason(reason: &str) -> String {
    match reason {
        "folder_too_large"
        | "space"
        | "traffic"
        | "daily"
        | "target_deleted"
        | "target_parent_deleted"
        | "source_missing"
        | "source_unreadable"
        | "storage_failed"
        | "cancelled" => reason.to_string(),
        _ if reason.starts_with("failure_limit:") => reason.to_string(),
        _ => format!("failure_limit:{reason}"),
    }
}
