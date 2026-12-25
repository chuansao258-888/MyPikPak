//! LUP-B12/B15/B16/B1A: the end of a job file is ONE store call; failed
//! files are counted from rows; pause/resume/cancel act on jobs in the same
//! frame through the engine; a deleted target stops the job with
//! `target_deleted`.

use mypikpak_domain::{
    error::DomainError,
    transfers::{TransferId, TransferState, UploadFolderJobState},
};

use crate::transfers::{
    engine::core::Engine,
    state::{UPLOAD_AUTO_RETRY_DELAY_MS, stable_code, transient_upload_code},
    store_call::store_call,
    upload::{WorkerOutcome, cleanup::cleanup_marker},
    views::FolderControlAction,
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
            self.scheduler.release_slot();
            return;
        };
        let prev_bytes = next.bytes;
        let size = next.fingerprint.size_bytes;
        let source_unavailable = matches!(outcome, WorkerOutcome::SourceUnavailable);
        let mut remove_task = false;
        let mut requeue_delay: Option<u64> = None;
        match outcome {
            WorkerOutcome::Completed(_)
            | WorkerOutcome::Stopped
            | WorkerOutcome::SourceUnavailable
                if cancel_pending =>
            {
                // LUP-B16 cancel: the row goes, half-sent server state is
                // cleaned through the TRF-U01 marker, cloud files stay.
                next.state = TransferState::Removed;
                let cleanup = cleanup_marker(self.upload.as_ref(), &next);
                let previous = runtime_state(self, id);
                let attempt = next.attempt;
                let removed = store_call(&self.store, {
                    let next = next.clone();
                    let cleanup = cleanup.clone();
                    move |store| {
                        store.remove_upload_folder_file(&next, previous, attempt, cleanup.as_ref())
                    }
                })
                .await;
                if removed.is_err() {
                    self.stop_job(&job_id, "storage_failed");
                }
                if let Some(cleanup) = cleanup {
                    self.spawn_upload_cleanup(cleanup);
                }
                let last_of_cancelled_job = self
                    .folder_jobs
                    .get_mut(&job_id)
                    .map(|job| {
                        job.open_tasks = job.open_tasks.saturating_sub(1);
                        job.open_tasks == 0
                            && job.record.state == UploadFolderJobState::Stopped
                            && job.record.reason.as_deref() == Some("cancelled")
                    })
                    .unwrap_or(false);
                if last_of_cancelled_job {
                    let removed = store_call(&self.store, {
                        let job_id = job_id.clone();
                        move |store| store.remove_upload_folder_job(&job_id)
                    })
                    .await;
                    if removed.is_ok() {
                        self.folder_jobs.remove(&job_id);
                        self.folders_removed.push(job_id.clone());
                    }
                }
                remove_task = true;
            }
            WorkerOutcome::Completed(receipt) => {
                next.bytes = size;
                next.receipt = Some(receipt);
                // LUP-B18: a re-send (ordinal beyond the walk) is a
                // verification attempt; its end does not count. The end check
                // decides landed vs failed and reverses the original count.
                let resend = is_resend_item(&next.item_key);
                let settled = if resend {
                    let previous = runtime_state(self, id);
                    let attempt = next.attempt;
                    store_call(&self.store, {
                        let next = next.clone();
                        move |store| store.remove_upload_folder_file(&next, previous, attempt, None)
                    })
                    .await
                } else {
                    // LUP-B12: counts up, task row + ledger row + checkpoint
                    // gone, one call, one transaction.
                    store_call(&self.store, {
                        let job_id = job_id.clone();
                        let id = id.clone();
                        move |store| store.complete_upload_folder_file(&job_id, &id, size)
                    })
                    .await
                };
                if let Err(error) = settled {
                    self.stop_job(&job_id, stable_code(error));
                    next.state = TransferState::Paused;
                    next.error = Some("storage_failed".into());
                    if self.save_upload(next).await.is_err() {
                        self.tasks.remove(id);
                        self.job_of_task.remove(id);
                    }
                    self.scheduler.release_slot();
                    self.pump().await;
                    return;
                }
                super::super::diag::record_upload_bytes(size.saturating_sub(prev_bytes));
                super::super::diag::record_upload_done();
                if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                    if !resend {
                        job.record.files_done += 1;
                        job.record.bytes_done += size;
                    }
                    job.failure_streak = 0;
                    job.open_tasks = job.open_tasks.saturating_sub(1);
                }
                self.notify_job_progress(&job_id, &next.relative_dir);
                remove_task = true;
            }
            WorkerOutcome::Stopped | WorkerOutcome::SourceUnavailable => {
                next.state = TransferState::Paused;
                if source_unavailable {
                    next.error = Some("source_unreadable".into());
                }
                if self.save_upload(next).await.is_err() {
                    self.stop_job(&job_id, "storage_failed");
                }
            }
            WorkerOutcome::Failed(error) => {
                let code = stable_code(error);
                // LUP-B15: session changes and cancels never count.
                if code == "session_changed" || code == "cancelled" {
                    next.state = TransferState::Paused;
                    next.error = None;
                    let _ = self.save_upload(next).await;
                } else if code == "drive_not_found" || code == "destination_unavailable" {
                    // LUP-B1A: the target folder is gone; the file waits.
                    self.stop_job(&job_id, "target_deleted");
                    next.state = TransferState::Queued;
                    next.error = None;
                    let _ = self.save_upload(next).await;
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
                    if self.save_upload(next).await.is_ok() {
                        requeue_delay = Some(UPLOAD_AUTO_RETRY_DELAY_MS[auto_retries as usize]);
                        if let Some(runtime) = self.tasks.get_mut(id) {
                            runtime.auto_retries = auto_retries + 1;
                        }
                    } else {
                        self.stop_job(&job_id, "storage_failed");
                    }
                } else {
                    // The final failure: the row stays in the store and is
                    // counted from there; it never stays in the engine.
                    next.state = TransferState::Failed;
                    next.error = Some(code.to_string());
                    if self.save_upload(next).await.is_err() {
                        self.stop_job(&job_id, "storage_failed");
                    }
                    super::super::diag::record_upload_failed();
                    self.note_job_failure(&job_id, code).await;
                    remove_task = true;
                }
            }
        }
        if remove_task {
            self.tasks.remove(id);
            self.job_of_task.remove(id);
        } else if let Some(runtime) = self.tasks.get_mut(id) {
            runtime.attempt = 0;
            runtime.stop = None;
            runtime.speed = None;
            runtime.hash_bytes = None;
        }
        if let Some(delay) = requeue_delay {
            self.schedule_job_file_retry(id, delay);
        }
        self.mark_job_dirty(&job_id);
        self.scheduler.release_slot();
        self.update_counts();
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check();
    }

    /// LUP-B17: the filling folder is listed at most every 10 s while open;
    /// the end check lists it once more at the end.
    // reuse-ignore: throttled completion-observer notify; name overlap with the interval constant only
    fn notify_job_progress(&mut self, job_id: &str, dir: &str) {
        let now = self.clock.now_ms();
        let Some(job) = self.folder_jobs.get_mut(job_id) else {
            return;
        };
        let last = job.last_list_notify_ms.get(dir).copied().unwrap_or(0);
        if now.saturating_sub(last) < crate::limits::UPLOAD_JOB_LIST_MIN_INTERVAL_MS {
            return;
        }
        job.last_list_notify_ms.insert(dir.to_string(), now);
        let (account, target) = (job.record.account.clone(), job.record.target.clone());
        if let Some(assembly) = self.upload.as_ref() {
            assembly.completion.notify(&account, target.as_ref());
        }
    }

    /// LUP-B15: refresh the row count, then stop the job after 100 final
    /// failures in a row or 1 000 in all.
    // reuse-ignore: counts a final failure from rows and applies the stop limits; name overlap with the limit constant only
    pub(in crate::transfers) async fn note_job_failure(&mut self, job_id: &str, code: &str) {
        let failed = store_call(&self.store, {
            let job_id = job_id.to_string();
            move |store| store.count_upload_folder_failures(&job_id)
        })
        .await
        .unwrap_or(0);
        let Some(job) = self.folder_jobs.get_mut(job_id) else {
            return;
        };
        job.files_failed = failed;
        job.failure_streak += 1;
        let stop = job.failure_streak >= crate::limits::UPLOAD_JOB_FAILURE_STREAK
            || failed >= crate::limits::UPLOAD_JOB_FAILURE_TOTAL;
        if stop {
            // The last reason stays on the job row.
            self.stop_job(job_id, &format!("failure_limit:{code}"));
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
        self.scheduler.enqueue(id.clone());
        self.pump().await;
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
        let targets: Vec<String> = if job_ids.is_empty() {
            let mut all: Vec<_> = self
                .folder_jobs
                .values()
                .map(|job| job.record.clone())
                .collect();
            all.sort_by_key(|job| job.position);
            all.into_iter().map(|job| job.job_id).collect()
        } else {
            job_ids
        };
        for job_id in targets {
            let Some(job) = self.folder_jobs.get(&job_id) else {
                continue;
            };
            let state = job.record.state;
            match action {
                FolderControlAction::Pause => {
                    if !matches!(
                        state,
                        UploadFolderJobState::Counting | UploadFolderJobState::Running
                    ) {
                        continue;
                    }
                    self.set_job_state(&job_id, UploadFolderJobState::Paused, None)
                        .await?;
                    self.pause_job_tasks(&job_id).await;
                }
                FolderControlAction::Resume => {
                    if state == UploadFolderJobState::Stopped
                        && self.folder_jobs[&job_id].record.reason.as_deref()
                            == Some("target_deleted")
                        && self.recreate_job_target(&job_id).await.is_err()
                    {
                        // The parent is gone too: only cancel is left.
                        continue;
                    }
                    if matches!(
                        state,
                        UploadFolderJobState::Paused | UploadFolderJobState::Stopped
                    ) {
                        let next = if self.folder_jobs[&job_id].record.files_total.is_none() {
                            UploadFolderJobState::Counting
                        } else {
                            UploadFolderJobState::Running
                        };
                        self.set_job_state(&job_id, next, None).await?;
                        if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                            job.failure_streak = 0;
                        }
                        self.resume_job_tasks(&job_id).await;
                        if next == UploadFolderJobState::Counting {
                            self.spawn_folder_count(job_id.clone());
                        }
                    }
                }
                FolderControlAction::RetryFailed => {
                    self.retry_job_failures(&job_id).await;
                    if state == UploadFolderJobState::Stopped {
                        let next = if self.folder_jobs[&job_id].record.files_total.is_none() {
                            UploadFolderJobState::Counting
                        } else {
                            UploadFolderJobState::Running
                        };
                        self.set_job_state(&job_id, next, None).await?;
                        if let Some(job) = self.folder_jobs.get_mut(&job_id) {
                            job.failure_streak = 0;
                        }
                        self.resume_job_tasks(&job_id).await;
                    }
                }
                FolderControlAction::Cancel | FolderControlAction::Remove => {
                    self.cancel_job(&job_id).await;
                }
            }
            self.mark_job_dirty(&job_id);
        }
        // The user action flushes in the same frame, not on the 500 ms timer.
        self.flush_folders();
        self.update_counts();
        self.pump().await;
        self.maybe_feed().await;
        self.maybe_check();
        Ok(())
    }

    pub(in crate::transfers) async fn set_job_state(
        &mut self,
        job_id: &str,
        state: UploadFolderJobState,
        reason: Option<String>,
    ) -> Result<(), DomainError> {
        let Some(job) = self.folder_jobs.get_mut(job_id) else {
            return Ok(());
        };
        job.record.state = state;
        job.record.reason = reason;
        if state == UploadFolderJobState::Done {
            job.record.completed_at = Some(self.clock.unix_ms());
        }
        let record = job.record.clone();
        store_call(&self.store, move |store| {
            store.update_upload_folder_job(&record)
        })
        .await
    }

    /// Queued files of a paused job become paused rows; running files end.
    async fn pause_job_tasks(&mut self, job_id: &str) {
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
            if next.state != TransferState::Queued {
                continue;
            }
            next.state = TransferState::Paused;
            if self.save_upload(next).await.is_ok() {
                self.scheduler.remove_queued(&id);
            }
        }
    }

    async fn resume_job_tasks(&mut self, job_id: &str) {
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
                if self.save_upload(next).await.is_err() {
                    continue;
                }
            }
            if let Some(runtime) = self.tasks.get_mut(&id) {
                runtime.auto_retries = 0;
            }
            self.scheduler.enqueue(id);
        }
    }

    /// LUP-B30 「重试」: failed rows re-enter the engine as queued tasks.
    // reuse-ignore: re-queues failed job rows; distinct from restore (shared vocabulary only)
    async fn retry_job_failures(&mut self, job_id: &str) {
        let failed = store_call(&self.store, {
            let job_id = job_id.to_string();
            move |store| store.load_upload_folder_failed_tasks(&job_id)
        })
        .await
        .unwrap_or_default();
        let now = self.clock.now_ms();
        for mut record in failed {
            let id = record.transfer_id.clone();
            if self.tasks.contains_key(&id) {
                continue;
            }
            // The runtime keeps the Failed state so `save_upload` fences the
            // row against its persisted state.
            let runtime = crate::transfers::runtime::Runtime::from_upload(record.clone(), now);
            self.tasks.insert(id.clone(), runtime);
            self.job_of_task.insert(id.clone(), job_id.to_string());
            record.state = TransferState::Queued;
            record.error = None;
            if self.save_upload(record).await.is_err() {
                self.tasks.remove(&id);
                self.job_of_task.remove(&id);
                continue;
            }
            if let Some(job) = self.folder_jobs.get_mut(job_id) {
                job.open_tasks += 1;
            }
            self.scheduler.enqueue(id);
        }
        let count = store_call(&self.store, {
            let job_id = job_id.to_string();
            move |store| store.count_upload_folder_failures(&job_id)
        })
        .await
        .unwrap_or(0);
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.files_failed = count;
        }
    }

    /// Cancel/remove: waiting rows go at once, running files get the stop
    /// signal and settle Removed (server cleanup through TRF-U01), the job
    /// row is deleted when no task is left.
    // reuse-ignore: cancels a job (waiting rows go, running settle Removed); parallels control_upload for normal files (distinct path)
    async fn cancel_job(&mut self, job_id: &str) {
        let ids: Vec<TransferId> = self
            .job_of_task
            .iter()
            .filter(|(_, job)| *job == job_id)
            .map(|(id, _)| id.clone())
            .collect();
        let mut running = false;
        for id in ids {
            let Some(runtime) = self.tasks.get_mut(&id) else {
                continue;
            };
            match runtime.task.state {
                TransferState::Queued | TransferState::Paused => {
                    let Some(mut next) = runtime.upload.clone() else {
                        continue;
                    };
                    let previous = next.state;
                    let attempt = next.attempt;
                    next.state = TransferState::Removed;
                    let cleanup = cleanup_marker(self.upload.as_ref(), &next);
                    let removed = store_call(&self.store, {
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
                    if removed.is_ok() {
                        if let Some(cleanup) = cleanup {
                            self.spawn_upload_cleanup(cleanup);
                        }
                        self.scheduler.remove_queued(&id);
                        self.tasks.remove(&id);
                        self.job_of_task.remove(&id);
                        if let Some(job) = self.folder_jobs.get_mut(job_id) {
                            job.open_tasks = job.open_tasks.saturating_sub(1);
                        }
                    }
                }
                TransferState::Running | TransferState::Pausing => {
                    runtime.cancel_pending = true;
                    let stop = runtime.stop.clone();
                    if let Some(stop) = stop {
                        let _ = stop.try_send(());
                    }
                    running = true;
                }
                _ => {}
            }
        }
        if running {
            // The job row stays until the last running file settles Removed;
            // mark it stopped so nothing new is fed meanwhile.
            self.stop_job(job_id, "cancelled");
            return;
        }
        let removed = store_call(&self.store, {
            let job_id = job_id.to_string();
            move |store| store.remove_upload_folder_job(&job_id)
        })
        .await;
        if removed.is_ok() {
            self.folder_jobs.remove(job_id);
            self.folders_removed.push(job_id.to_string());
        }
    }

    /// LUP-B1A 「继续」: make the folder of the job again under its recorded
    /// parent; when the parent is gone too, only cancel is left.
    async fn recreate_job_target(&mut self, job_id: &str) -> Result<(), DomainError> {
        let Some((assembly, current)) = self.upload.clone().zip(self.current.clone()) else {
            return Err(DomainError::UnsupportedCapability);
        };
        let Some(job) = self.folder_jobs.get(job_id) else {
            return Ok(());
        };
        let (parent, name) = (
            job.record.target_parent.clone(),
            job.record.target_label.clone(),
        );
        let request_id = format!("folder-recreate-{job_id}");
        let created = assembly
            .drive
            .create_folder(
                &current.session_id,
                &request_id,
                parent.clone(),
                name.clone(),
            )
            .await;
        let entry = match created {
            Ok(mypikpak_domain::drive::FolderCreateOutcome::Created(entry)) => entry.id,
            Ok(mypikpak_domain::drive::FolderCreateOutcome::NameConflict { .. }) => {
                // A folder of this name exists again (e.g. the user made it):
                // adopt it instead of inventing a second one.
                self.find_folder_by_name(&assembly, &current.session_id, parent.as_ref(), &name)
                    .await?
            }
            Err(DomainError::DriveNotFound) => {
                self.stop_job(job_id, "target_parent_deleted");
                return Err(DomainError::DriveNotFound);
            }
            Err(error) => return Err(error),
        };
        if let Some(job) = self.folder_jobs.get_mut(job_id) {
            job.record.target = Some(entry.clone());
        }
        for runtime in self.tasks.values_mut() {
            if let Some(upload) = runtime.upload.as_mut()
                && self
                    .job_of_task
                    .get(&upload.transfer_id)
                    .map(String::as_str)
                    == Some(job_id)
            {
                upload.target = Some(entry.clone());
            }
        }
        Ok(())
    }

    async fn find_folder_by_name(
        &self,
        assembly: &crate::transfers::upload::UploadAssembly,
        session: &str,
        parent: Option<&mypikpak_domain::drive::EntryId>,
        name: &str,
    ) -> Result<mypikpak_domain::drive::EntryId, DomainError> {
        let mut cursor = None;
        for _ in 0..crate::limits::DISCOVERY_MAX_PAGES {
            let page = assembly
                .drive
                .list_folders(session, parent.cloned(), cursor)
                .await?;
            if let Some(entry) = page.items.into_iter().find(|entry| {
                entry.kind == mypikpak_domain::drive::EntryKind::Folder && entry.name == name
            }) {
                return Ok(entry.id);
            }
            let Some(next) = page.next_cursor else {
                break;
            };
            cursor = Some(next);
        }
        Err(DomainError::DriveNotFound)
    }
}

fn runtime_state(engine: &Engine, id: &TransferId) -> TransferState {
    engine
        .tasks
        .get(id)
        .map(|runtime| runtime.task.state)
        .unwrap_or(TransferState::Queued)
}

/// `item_key` is `<job>:<ordinal:010>`; a re-send ordinal sits beyond every
/// real walk position (LUP-B18).
// reuse-ignore: parses the resend ordinal from item_key; name overlap with the ordinal constant only
fn is_resend_item(item_key: &str) -> bool {
    item_key
        .rsplit(':')
        .next()
        .and_then(|ordinal| ordinal.parse::<u64>().ok())
        .is_some_and(|ordinal| ordinal >= crate::limits::UPLOAD_JOB_RESEND_ORDINAL_BASE)
}
