//! LUP-B12/B15/B16/B1A: the end of a job file is ONE store call; failed
//! files are counted from rows; pause/resume/cancel act on jobs in the same
//! frame through the engine; a deleted target stops the job with
//! `target_deleted`.

use mypikpak_domain::transfers::{TransferId, TransferState, UploadTaskRecord};

use crate::transfers::{
    engine::core::Engine,
    state::{UPLOAD_AUTO_RETRY_DELAY_MS, stable_code, transient_upload_code},
    store_call::store_call,
    upload::{WorkerOutcome, cleanup::cleanup_marker},
};

impl Engine {
    /// The settle of a job file. Never emits a task event (LUP-B17); the
    /// folders flush carries the change.
    // reuse-ignore: settles a job file (one transaction, no per-file event); parallels settle_upload for normal files (distinct path)
    pub(in crate::transfers) async fn settle_job_file(
        &mut self,
        id: &TransferId,
        job_id: String,
        outcome: WorkerOutcome,
    ) {
        let Some((mut next, cancel_pending, auto_retries, _)) = self.settle_context(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        let prev_bytes = next.bytes;
        let size = next.fingerprint.size_bytes;
        let source_unavailable = matches!(outcome, WorkerOutcome::SourceUnavailable);
        let unsent = self
            .tasks
            .get(id)
            .is_some_and(|runtime| runtime.already_on_server);
        let mut requeue_delay: Option<u64> = None;
        let held = self.end_run(&next.operation, &outcome);
        match outcome {
            WorkerOutcome::Completed(_)
            | WorkerOutcome::Stopped
            | WorkerOutcome::SourceUnavailable
            | WorkerOutcome::Failed(_)
                if cancel_pending =>
            {
                // LUP-B16 cancel: the row goes, half-sent server state is
                // cleaned through the TRF-U01 marker, cloud files stay.
                let previous = next.state;
                next.state = TransferState::Removed;
                let cleanup = cleanup_marker(self.upload.as_ref(), &next);
                let attempt = next.attempt;
                let removed = self
                    .write_folder_store({
                        let next = next.clone();
                        let cleanup = cleanup.clone();
                        move |store| {
                            store.remove_upload_folder_file(
                                &next,
                                previous,
                                attempt,
                                cleanup.as_ref(),
                            )
                        }
                    })
                    .await;
                match removed {
                    Ok(()) => {
                        if let Some(cleanup) = cleanup {
                            self.spawn_upload_cleanup(cleanup);
                        }
                        self.end_job_task(&job_id, id);
                        if self
                            .folder_jobs
                            .get(&job_id)
                            .is_some_and(|job| job.open_tasks == 0)
                        {
                            let _ = self.remove_cancelled_job(&job_id).await;
                        }
                    }
                    Err(_) => self.park_unsettled_job_file(id, next),
                }
            }
            WorkerOutcome::Completed(receipt) => {
                next.bytes = size;
                next.receipt = Some(receipt);
                // Keep live totals stable until comparison settles a repeated file.
                let resend =
                    mypikpak_domain::transfers::is_upload_job_resend_operation(&next.operation);
                let settled = if resend {
                    let previous = runtime_state(self, id);
                    let attempt = next.attempt;
                    self.write_folder_store({
                        let next = next.clone();
                        move |store| store.remove_upload_folder_file(&next, previous, attempt, None)
                    })
                    .await
                } else {
                    let account = next.account.clone();
                    // LUP-B12: counts up, task row + ledger row + checkpoint
                    // gone, one call, one transaction.
                    self.write_folder_store({
                        let job_id = job_id.clone();
                        let id = id.clone();
                        move |store| store.complete_upload_folder_file(&account, &job_id, &id, size)
                    })
                    .await
                };
                if let Err(error) = settled {
                    self.stop_job(&job_id, stable_code(error)).await;
                    // F21: the settle was not stored; the cloud is checked
                    // before the file is sent again.
                    next.state = TransferState::Paused;
                    next.error = Some("storage_failed".into());
                    next.needs_reprobe = true;
                    self.park_unsettled_job_file(id, next);
                } else {
                    super::super::diag::record_upload_bytes(size.saturating_sub(prev_bytes));
                    super::super::diag::record_upload_done();
                    if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                        if !resend {
                            job.record.files_done += 1;
                            job.record.bytes_done += size;
                            if unsent {
                                job.add_unsent(size);
                            }
                        }
                        job.failure_streak = 0;
                    }
                    self.end_job_task(&job_id, id);
                    self.notify_job_progress(&job_id);
                }
            }
            WorkerOutcome::Stopped | WorkerOutcome::Failed(_) if held => {
                // LUP-B23 to B25: it waits for the gate, or for the job when
                // that was paused meanwhile.
                next.state = TransferState::Queued;
                next.error = None;
                next.needs_reprobe |= matches!(
                    outcome,
                    WorkerOutcome::Failed(mypikpak_domain::error::DomainError::OutcomeUnknown)
                );
                if self.save_upload(next.clone()).await.is_err() {
                    self.park_unsettled_job_file(id, next);
                    self.stop_job(&job_id, "storage_failed").await;
                } else if self
                    .job_feed_state(&job_id)
                    .is_some_and(|(feedable, _)| feedable)
                {
                    self.scheduler.enqueue_kind(
                        id.clone(),
                        crate::transfers::scheduler::TransferKind::Upload,
                    );
                }
            }
            WorkerOutcome::Stopped | WorkerOutcome::SourceUnavailable => {
                next.state = TransferState::Paused;
                if source_unavailable {
                    next.error = Some("source_unreadable".into());
                }
                if self.save_upload(next.clone()).await.is_err() {
                    self.park_unsettled_job_file(id, next);
                    self.stop_job(&job_id, "storage_failed").await;
                } else if self
                    .job_feed_state(&job_id)
                    .is_some_and(|(feedable, _)| feedable)
                {
                    self.stop_job(
                        &job_id,
                        if source_unavailable {
                            "source_unreadable"
                        } else {
                            "cancelled_worker"
                        },
                    )
                    .await;
                }
            }
            WorkerOutcome::Failed(error) => {
                let code = stable_code(error);
                // LUP-B15: session changes and cancels never count.
                if code == "session_changed" || code == "cancelled" {
                    next.state = TransferState::Paused;
                    next.error = None;
                    self.persist_job_file_or_stop(&job_id, id, next).await;
                    if code == "cancelled"
                        && self
                            .job_feed_state(&job_id)
                            .is_some_and(|(feedable, _)| feedable)
                    {
                        self.stop_job(&job_id, "cancelled_worker").await;
                    }
                } else if code == "storage_failed" {
                    next.state = TransferState::Paused;
                    next.error = Some(code.into());
                    next.needs_reprobe = true;
                    self.park_unsettled_job_file(id, next);
                    self.stop_job(&job_id, code).await;
                } else if code == "drive_not_found" || code == "destination_unavailable" {
                    // LUP-B1A: the target folder is gone; the file waits.
                    self.stop_job(&job_id, "target_deleted").await;
                    next.state = TransferState::Queued;
                    next.error = None;
                    self.persist_job_file_or_stop(&job_id, id, next).await;
                } else if (transient_upload_code(Some(code)) || code == "outcome_unknown")
                    && (auto_retries as usize) < UPLOAD_AUTO_RETRY_DELAY_MS.len()
                {
                    // LUP-B15: while it waits for a retry the file is queued,
                    // not failed, and no failure is counted.
                    next.state = TransferState::Queued;
                    next.error = None;
                    if code == "outcome_unknown" {
                        next.needs_reprobe = true;
                    }
                    if self.save_upload(next.clone()).await.is_ok() {
                        requeue_delay = Some(UPLOAD_AUTO_RETRY_DELAY_MS[auto_retries as usize]);
                        if let Some(runtime) = self.tasks.get_mut(id) {
                            runtime.auto_retries = auto_retries + 1;
                        }
                    } else {
                        self.park_unsettled_job_file(id, next);
                        self.stop_job(&job_id, "storage_failed").await;
                    }
                } else {
                    // The final failure: the row stays in the store and is
                    // counted from there; it never stays in the engine.
                    next.state = TransferState::Failed;
                    next.error = Some(code.to_string());
                    if self.save_upload(next.clone()).await.is_err() {
                        self.park_unsettled_job_file(id, next);
                        self.stop_job(&job_id, "storage_failed").await;
                    } else {
                        super::super::diag::record_upload_failed();
                        self.note_job_failure(&job_id, code).await;
                        self.end_job_task(&job_id, id);
                    }
                }
            }
        }
        if let Some(runtime) = self.tasks.get_mut(id) {
            runtime.attempt = 0;
            runtime.stop = None;
            runtime.speed = None;
            runtime.hash_bytes = None;
        }
        if let Some(delay) = requeue_delay {
            self.schedule_job_file_retry(id, delay);
        }
        self.mark_job_dirty(&job_id);
        self.scheduler.release_slot(id);
        self.update_counts();
        self.maybe_notify_drop(&job_id);
    }

    async fn persist_job_file_or_stop(
        &mut self,
        job_id: &str,
        id: &TransferId,
        next: UploadTaskRecord,
    ) {
        if self.save_upload(next.clone()).await.is_err() {
            self.park_unsettled_job_file(id, next);
            self.stop_job(job_id, "storage_failed").await;
        }
    }

    fn park_unsettled_job_file(&mut self, id: &TransferId, next: UploadTaskRecord) {
        if let Some(runtime) = self.tasks.get_mut(id) {
            runtime.task.state = TransferState::Paused;
            runtime.unsettled_upload = Some(next);
        }
    }

    /// The step after a settled job file: next uploads, next portion, end check.
    /// Not part of the settle, which `pump` itself can reach through a failed start.
    pub(in crate::transfers) async fn after_job_file(&mut self) {
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check().await;
    }

    /// F1: the one place a job task ends (open count, map, streak).
    pub(in crate::transfers) fn end_job_task(&mut self, job_id: &str, id: &TransferId) {
        self.tasks.remove(id);
        self.job_of_task.remove(id);
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.open_tasks = job.open_tasks.saturating_sub(1);
        }
    }

    /// LUP-B17/F9: the target folder is listed at most every 10 s across all
    /// jobs (one throttle per account and target); the end check lists it once
    /// more at the end.
    // reuse-ignore: throttled completion-observer notify; name overlap with the interval constant only
    fn notify_job_progress(&mut self, job_id: &str) {
        let Some((account, target)) = self
            .folder_jobs
            .get(job_id)
            .map(|job| (job.record.account.clone(), job.record.target.clone()))
        else {
            return;
        };
        self.notify_target_throttled(&account, target.as_ref(), false);
    }

    /// F9: one list throttle per (account, target folder) for all jobs; the
    /// settle notify and the end-of-job notify share it.
    pub(in crate::transfers) fn notify_target_throttled(
        &mut self,
        account: &mypikpak_domain::session::AccountScope,
        target: Option<&mypikpak_domain::drive::EntryId>,
        job_ended: bool,
    ) {
        let now = self.clock.now_ms();
        let key = (account.clone(), target.cloned());
        if self.last_list_notify_ms.get(&key).is_some_and(|&last| {
            now.saturating_sub(last) < crate::limits::UPLOAD_JOB_LIST_MIN_INTERVAL_MS
        }) {
            return;
        }
        self.last_list_notify_ms.insert(key, now);
        if let Some(observer) = self
            .upload
            .as_ref()
            .and_then(|assembly| assembly.completion.observer())
        {
            if job_ended {
                observer.upload_job_ended(account, target);
            } else {
                observer.upload_completed(account, target);
            }
        }
    }

    /// LUP-B17: the last files of a job are listed too; within the 10 s of the
    /// list before, the list waits for the rest of them.
    // reuse-ignore: arms a timer for a list of the cloud folder; mark_job_dirty arms the flush of the page
    pub(super) fn list_target_at_end(
        &mut self,
        account: &mypikpak_domain::session::AccountScope,
        target: Option<&mypikpak_domain::drive::EntryId>,
    ) {
        let (account, target) = (account.clone(), target.cloned());
        let now = self.clock.now_ms();
        let wait = self
            .last_list_notify_ms
            .get(&(account.clone(), target.clone()))
            .map_or(0, |last| {
                crate::limits::UPLOAD_JOB_LIST_MIN_INTERVAL_MS
                    .saturating_sub(now.saturating_sub(*last))
            });
        if wait == 0 {
            self.notify_target_throttled(&account, target.as_ref(), true);
            return;
        }
        let Some(epoch) = self.current.as_ref().map(|current| current.epoch) else {
            return;
        };
        let tx = self.commands.clone();
        self.spawns.spawn(
            "transfer.upload-folder-list",
            crate::shared::tasks::TaskScope::Global,
            async move {
                crate::shared::retry::sleep_ms(wait).await;
                let _ = tx.send(
                    crate::transfers::engine::core::EngineCommand::UploadFolderListDue {
                        account,
                        target,
                        epoch,
                    },
                );
            },
        );
    }

    /// LUP-B15: refresh the row count, then stop the job after 100 final
    /// failures in a row or 1 000 in all.
    // reuse-ignore: counts a final failure from rows and applies the stop limits; name overlap with the limit constant only
    pub(in crate::transfers) async fn note_job_failure(&mut self, job_id: &str, code: &str) {
        let Some(account) = self
            .folder_jobs
            .get(job_id)
            .map(|job| job.record.account.clone())
        else {
            return;
        };
        let failed = store_call(&self.store, {
            let job_id = job_id.to_string();
            move |store| store.count_upload_folder_failures(&account, &job_id)
        })
        .await;
        let Ok(failed) = failed else {
            self.stop_job(job_id, "storage_failed").await;
            return;
        };
        let Some(job) = self.folder_jobs.get_mut(job_id) else {
            return;
        };
        job.files_failed = failed;
        job.failure_streak += 1;
        let stop = job.failure_streak >= crate::limits::UPLOAD_JOB_FAILURE_STREAK
            || failed >= crate::limits::UPLOAD_JOB_FAILURE_TOTAL;
        if stop {
            // The last reason stays on the job row.
            self.stop_job(job_id, &format!("failure_limit:{code}"))
                .await;
        }
    }

    // reuse-ignore: arms a job-file retry timer (row stays queued); parallels schedule_upload_auto_retry for normal files (distinct path)
    fn schedule_job_file_retry(&mut self, id: &TransferId, delay: u64) {
        let Some(epoch) = self.current.as_ref().map(|current| current.epoch) else {
            return;
        };
        let tx = self.commands.clone();
        let id = id.clone();
        self.spawns.spawn(
            "transfer.upload-folder-retry",
            crate::shared::tasks::TaskScope::Global,
            async move {
                crate::shared::retry::sleep_ms(delay).await;
                super::super::diag::record_upload_wait_ms(delay);
                let _ = tx.send(
                    crate::transfers::engine::core::EngineCommand::UploadFolderRetry { id, epoch },
                );
            },
        );
    }

    // reuse-ignore: applies a job-file retry timer; distinct from restore (shared vocabulary only)
    pub(in crate::transfers) async fn handle_job_file_retry(
        &mut self,
        id: &TransferId,
        epoch: u64,
    ) {
        if self.current.as_ref().map(|current| current.epoch) != Some(epoch) {
            return;
        }
        let Some(runtime) = self.tasks.get(id) else {
            return;
        };
        if runtime.task.state != TransferState::Queued {
            return;
        }
        let feedable = self
            .job_of_task
            .get(id)
            .and_then(|job_id| self.folder_jobs.get(job_id))
            .is_some_and(|job| job.record.state.feedable());
        if !feedable {
            return;
        }
        super::super::diag::record_upload_retry();
        self.scheduler.enqueue_kind(
            id.clone(),
            crate::transfers::scheduler::TransferKind::Upload,
        );
        self.pump().await;
    }
}

fn runtime_state(engine: &Engine, id: &TransferId) -> TransferState {
    engine
        .tasks
        .get(id)
        .map(|runtime| runtime.task.state)
        .unwrap_or(TransferState::Queued)
}
