use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    transfers::{
        PrivatePath, StagingState, TransferId, TransferState, TransferTask, UploadTaskRecord,
    },
};
use tokio::sync::mpsc;

use super::cleanup::cleanup_marker;
use super::pace::UploadAnswer;
use super::ports::{UploadCheckpoint, UploadMultipartCheckpoint, UploadRemoteRef};
use super::runner::{UploadFence, UploadWorker, WorkerOutcome};
use crate::transfers::{
    engine::core::{Engine, WorkerReport},
    runtime::Runtime,
    state::{
        PROGRESS_TICK_MS, is_quota_code, stable_code, transient_upload_code, transient_upload_error,
    },
    store_call::store_call,
    views::{ControlAction, TransferUpdate},
};

impl Runtime {
    pub(in crate::transfers) fn from_upload(record: UploadTaskRecord, now: u64) -> Self {
        let task = TransferTask {
            transfer_id: record.transfer_id.clone(),
            account_scope: record.account.clone(),
            request_id: String::new(),
            source_entry_id: EntryId(String::new()),
            source_identity: String::new(),
            display_name: record
                .receipt
                .as_ref()
                .map_or_else(|| record.name.clone(), |receipt| receipt.final_name.clone()),
            category: EntryCategory::Other,
            relative_dir: record.relative_dir.clone(),
            total_bytes: Some(record.fingerprint.size_bytes),
            transferred_bytes: record.bytes,
            state: record.state,
            staging_state: StagingState::None,
            staging: None,
            destination_path: PrivatePath(String::new()),
            destination_label: record.target_label.clone(),
            commit: None,
            final_file: None,
            removal_intent: false,
            error_code: record.error.clone(),
            created_at_ms: record.created_at,
            updated_at_ms: record.created_at,
            completed_at_ms: record.completed_at,
        };
        let mut runtime = Self::new(task, now);
        runtime.upload = Some(record);
        runtime
    }

    fn apply_upload(&mut self, record: UploadTaskRecord) {
        self.task.state = record.state;
        self.task.transferred_bytes = record.bytes;
        self.task.completed_at_ms = record.completed_at;
        self.task.error_code.clone_from(&record.error);
        if let Some(receipt) = &record.receipt {
            self.task.display_name.clone_from(&receipt.final_name);
        }
        self.upload = Some(record);
    }
}

impl Engine {
    pub(in crate::transfers) async fn register_uploads(
        &mut self,
        expected: &str,
        epoch: u64,
        tasks: Vec<UploadTaskRecord>,
    ) -> Result<(), DomainError> {
        self.ensure_session(expected).await?;
        self.fence(expected, Some(epoch))?;
        for record in tasks {
            let id = record.transfer_id.clone();
            let runtime = Runtime::from_upload(record, self.clock.now_ms());
            let view = runtime.view();
            self.scheduler.enqueue_kind(
                id.clone(),
                crate::transfers::scheduler::TransferKind::Upload,
            );
            self.tasks.insert(id, runtime);
            self.emit(TransferUpdate::Task(view));
        }
        // Publish upload open counts before `pump()` launches workers so LUP-B04
        // sees the batch size on the very first stage line.
        self.update_counts();
        self.pump().await;
        Ok(())
    }

    pub(in crate::transfers) async fn save_upload(
        &mut self,
        mut next: UploadTaskRecord,
    ) -> Result<(), DomainError> {
        let runtime = self
            .tasks
            .get(&next.transfer_id)
            .ok_or(DomainError::TransferNotFound)?;
        let previous = runtime
            .upload
            .as_ref()
            .ok_or(DomainError::TransferNotFound)?;
        if matches!(next.state, TransferState::Completed) {
            next.completed_at = Some(self.clock.unix_ms());
        }
        let cleanup = cleanup_marker(self.upload.as_ref(), &next);
        // TRF-U01: the create intent only guards an unfinished create.
        if matches!(
            next.state,
            TransferState::Completed | TransferState::Removed
        ) {
            next.create_issued = false;
            next.remote_file_id = None;
            next.remote_task_id = None;
        }
        let (state, attempt) = (previous.state, previous.attempt);
        let (saved, marker) = (next.clone(), cleanup.clone());
        let write = move |store: &dyn crate::transfers::ports::TransferStore| match &marker {
            Some(marker) => store.save_removed_upload(&saved, state, attempt, marker),
            None => store.save_upload(&saved, state, attempt),
        };
        if self.job_of_task.contains_key(&next.transfer_id) {
            self.write_folder_store(write).await?;
        } else {
            store_call(&self.store, write).await?;
        }
        if state != next.state
            && !self.job_of_task.contains_key(&next.transfer_id)
            && let Some(assembly) = &self.upload
        {
            use mypikpak_domain::library::UploadOutcome;
            let receipt = next
                .receipt
                .as_ref()
                .map(|r| (r.remote_entry_id.0.clone(), r.final_name.clone()));
            let outcome = UploadOutcome::from_state(next.state, receipt, next.error.clone());
            if outcome != UploadOutcome::Pending
                && !matches!(state, TransferState::Completed | TransferState::Failed)
            {
                assembly
                    .completion
                    .upload_settled(&next.account, &next.request_id, &outcome);
            }
        }
        if let Some(runtime) = self.tasks.get_mut(&next.transfer_id) {
            runtime.apply_upload(next);
        }
        if let Some(cleanup) = cleanup {
            self.spawn_upload_cleanup(cleanup);
        }
        Ok(())
    }

    pub(in crate::transfers) async fn recover_upload(
        &self,
        record: &mut UploadTaskRecord,
    ) -> Result<(), DomainError> {
        if record.state.is_active() || record.state == TransferState::Paused {
            let (previous, attempt) = (record.state, record.attempt);
            record.state = TransferState::Paused;
            record.needs_reprobe = true;
            record.error = Some("restarted".into());
            store_call(&self.store, {
                let record = record.clone();
                move |store| store.save_upload(&record, previous, attempt)
            })
            .await?;
        }
        Ok(())
    }

    pub(in crate::transfers) async fn start_upload(&mut self, id: &TransferId) {
        if let Some(job_id) = self.job_of_task.get(id)
            && !self
                .job_feed_state(job_id)
                .is_some_and(|(feedable, _)| feedable)
        {
            self.scheduler.release_slot(id);
            return;
        }
        let Some(mut record) = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
        else {
            self.scheduler.release_slot(id);
            return;
        };
        let Some((assembly, current)) = self.upload.clone().zip(self.current.as_ref()) else {
            self.scheduler.release_slot(id);
            return;
        };
        let attempt = self
            .attempts
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        record.attempt = attempt;
        record.state = TransferState::Running;
        record.error = None;
        let fence = UploadFence {
            session: self.session.clone(),
            capability: self.capability.clone(),
            expected: current.session_id.clone(),
            epoch: current.epoch,
        };
        if let Err(error) = self.save_upload(record.clone()).await {
            self.fail_runtime(id, error).await;
            return;
        }
        let multipart_checkpoint = self.load_multipart_checkpoint(id).await;
        let (tx, stop) = mpsc::channel(1);
        let Some(runtime) = self.tasks.get_mut(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        runtime.attempt = attempt;
        runtime.stop = Some(tx);
        runtime.speed = None;
        runtime.already_on_server = false;
        runtime.speed_window = (self.clock.now_ms(), record.bytes);
        let checkpoint = runtime.upload_checkpoint.clone();
        let view = runtime.view();
        if let Some(job_id) = self.job_of_task.get(id).cloned() {
            self.mark_job_dirty(&job_id);
        }
        self.emit(TransferUpdate::Task(view));
        let worker = UploadWorker {
            record,
            assembly,
            fence,
            reports: self.reports.clone(),
            stop: std::sync::Arc::new(tokio::sync::Mutex::new(stop)),
            checkpoint,
            multipart_checkpoint,
            upload_connections: std::sync::Arc::clone(&self.upload_connections),
            upload_byte_budget: std::sync::Arc::clone(&self.upload_byte_budget),
            rate: std::sync::Arc::clone(&self.rate),
            pace: std::sync::Arc::clone(&self.pace),
        };
        // TRF-D06: the same supervision as the download worker; a panic settles
        // the row through the upload worker's own failure report.
        self.spawn_supervised(
            "upload",
            attempt,
            worker.run(),
            WorkerReport::UploadSettled {
                id: id.clone(),
                attempt,
                status: WorkerOutcome::Failed(DomainError::NetworkFailed),
            },
        );
    }

    /// The persisted multipart breakpoint (TRF-U04), if any.
    pub(in crate::transfers) async fn load_multipart_checkpoint(
        &self,
        id: &TransferId,
    ) -> Option<UploadMultipartCheckpoint> {
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.load_upload_multipart_checkpoint(&id)
        })
        .await
        .ok()
        .flatten()
    }

    pub(in crate::transfers) async fn control_upload(
        &mut self,
        action: ControlAction,
        id: &TransferId,
    ) -> Result<bool, DomainError> {
        use ControlAction::{Cancel, Pause, Resume, Retry};
        use TransferState::{Failed, Paused, Pausing, Queued, Removed, Running};
        // LUP-B16: job files are controlled through their job, not per file.
        if self.job_of_task.contains_key(id) {
            return Ok(false);
        }
        let Some(mut next) = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
        else {
            return Ok(false);
        };
        let mut reset_checkpoint = false;
        let mut user_requeue = false;
        match (action, next.state) {
            (Pause, Queued) => next.state = Paused,
            (Cancel, Queued) => next.state = Removed,
            (Pause | Cancel, Running) => next.state = Pausing,
            (Cancel, Pausing) => {
                let Some(runtime) = self.tasks.get_mut(id) else {
                    return Ok(false);
                };
                runtime.cancel_pending = true;
                return Ok(true);
            }
            (Resume, Paused)
                if next.error.as_deref() != Some("source_unreadable") || next.needs_reprobe =>
            {
                next.state = Queued;
                next.error = None;
                user_requeue = true;
            }
            // TRF-U06: a Retry on an ambiguous row runs the reconcile first;
            // only an unconfirmed row re-runs (the re-queue happens when the
            // answer arrives).
            (Retry, Failed) if next.error.as_deref() == Some("outcome_unknown") => {
                let (attempt, operation) = (next.attempt, next.operation.clone());
                let Some(runtime) = self.tasks.get_mut(id) else {
                    return Ok(false);
                };
                runtime.auto_retries = 0;
                runtime.auto_reconciled_attempt = 0;
                self.spawn_upload_reconcile(id.clone(), attempt, operation);
                return Ok(true);
            }
            (Retry, Failed)
                if matches!(
                    next.error.as_deref(),
                    Some(
                        "checkpoint_rejected"
                            | "network_failed"
                            | "source_unreadable"
                            | "storage_failed"
                            | "rate_limited"
                            // TRF-U06 (I-06): transient codes are retryable.
                            | "drive_timeout"
                            // SPC-B01: user-retryable quota refusals, never auto-retried.
                            | "drive_space_full"
                            | "traffic_quota_reached"
                            | "daily_task_limit"
                    )
                ) =>
            {
                // TRF-U04: only a rejected checkpoint throws breakpoints away.
                let rejected = next.error.as_deref() == Some("checkpoint_rejected");
                next.state = Queued;
                next.error = None;
                let resumable = self
                    .tasks
                    .get(id)
                    .is_some_and(|runtime| runtime.upload_checkpoint.is_some())
                    || self.load_multipart_checkpoint(id).await.is_some();
                if rejected || !resumable {
                    next.bytes = 0;
                    reset_checkpoint = true;
                }
                user_requeue = true;
            }
            _ => return Ok(false),
        }
        let state = next.state;
        let operation = next.operation.clone();
        self.save_upload(next).await?;
        if user_requeue {
            // LUP-B25: 「继续」 of a single upload opens the gate as well.
            self.pace.reopen();
            self.emit_pace();
        }
        if action == Retry && user_requeue {
            super::diag::record_upload_retry();
        }
        let Some(runtime) = self.tasks.get_mut(id) else {
            return Ok(false);
        };
        if user_requeue {
            // TRF-U05 (f): the automatic budget restarts with a user action.
            runtime.auto_retries = 0;
            runtime.auto_reconciled_attempt = 0;
        }
        if reset_checkpoint {
            runtime.upload_checkpoint = None;
            let _ = store_call(&self.store, {
                let id = id.clone();
                move |store| store.clear_upload_multipart_checkpoint(&id)
            })
            .await;
        }
        if state == Pausing {
            runtime.cancel_pending = action == Cancel;
            if let Some(stop) = &runtime.stop {
                let _ = stop.try_send(());
            }
            // LUP-B28: also when it waits for its pass.
            self.pace.cancel(&operation);
        }
        if state == Queued {
            self.scheduler.enqueue_kind(
                id.clone(),
                crate::transfers::scheduler::TransferKind::Upload,
            );
        } else {
            self.scheduler.remove_queued(id);
        }
        if state == Removed {
            self.tasks.remove(id);
            self.emit(TransferUpdate::Removed(id.clone()));
        } else {
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
        Ok(true)
    }

    pub(in crate::transfers) async fn remove_upload(
        &mut self,
        id: &TransferId,
    ) -> Result<(), DomainError> {
        // LUP-B16: a job file is removed through its job.
        if self.job_of_task.contains_key(id) {
            return Err(DomainError::InvalidInput);
        }
        let mut next = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
            .ok_or(DomainError::TransferNotFound)?;
        next.state = TransferState::Removed;
        self.save_upload(next).await?;
        self.tasks.remove(id);
        self.emit(TransferUpdate::Removed(id.clone()));
        Ok(())
    }

    pub(in crate::transfers) async fn checkpoint_upload(
        &mut self,
        id: &TransferId,
        checkpoint: UploadCheckpoint,
    ) -> Result<(), DomainError> {
        let mut next = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
            .ok_or(DomainError::TransferNotFound)?;
        let prev_bytes = next.bytes;
        next.bytes = checkpoint.next_offset;
        next.needs_reprobe = false;
        self.save_upload(next).await?;
        super::diag::record_upload_bytes(checkpoint.next_offset.saturating_sub(prev_bytes));
        let Some(runtime) = self.tasks.get_mut(id) else {
            return Err(DomainError::TransferNotFound);
        };
        runtime.upload_checkpoint = Some(checkpoint);
        let now = self.clock.now_ms();
        let (from, bytes) = runtime.speed_window;
        if now.saturating_sub(from) >= 1000 {
            runtime.speed = Some(
                runtime
                    .task
                    .transferred_bytes
                    .saturating_sub(bytes)
                    .saturating_mul(1000)
                    / (now - from),
            );
            runtime.speed_window = (now, runtime.task.transferred_bytes);
        }
        if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
            runtime.last_tick_ms = now;
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
        Ok(())
    }

    /// TRF-U01: durably mark the create as issued before the write goes out.
    /// Any reference from a previous, unresolvable attempt is dropped: this is
    /// the TRF-U02 `Absent` point where a fresh create becomes allowed.
    pub(in crate::transfers) async fn record_upload_create_intent(
        &mut self,
        id: &TransferId,
    ) -> Result<(), DomainError> {
        let mut next = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
            .ok_or(DomainError::TransferNotFound)?;
        if next.create_issued && next.remote_file_id.is_none() && next.remote_task_id.is_none() {
            return Ok(());
        }
        next.create_issued = true;
        next.remote_file_id = None;
        next.remote_task_id = None;
        self.save_upload(next).await
    }

    /// TRF-U01: persist the references a probe returned, right after it lands.
    pub(in crate::transfers) async fn save_upload_remote_refs(
        &mut self,
        id: &TransferId,
        remote: UploadRemoteRef,
    ) -> Result<(), DomainError> {
        let mut next = self
            .tasks
            .get(id)
            .and_then(|runtime| runtime.upload.clone())
            .ok_or(DomainError::TransferNotFound)?;
        if remote.remote_file_id.is_none() && remote.task_id.is_none() && remote.receipt.is_none() {
            return Ok(());
        }
        next.create_issued = true;
        if remote.remote_file_id.is_some() {
            next.remote_file_id = remote.remote_file_id;
        }
        if remote.task_id.is_some() {
            next.remote_task_id = remote.task_id;
        }
        if let Some(receipt) = remote.receipt {
            next.receipt = Some(receipt);
        }
        self.save_upload(next).await
    }

    /// The shared settle preamble: the upload record plus the runtime flags a
    /// settle reads. `None` means the task is gone (the caller releases the slot).
    pub(in crate::transfers) fn settle_context(
        &self,
        id: &TransferId,
    ) -> Option<(UploadTaskRecord, bool, u32, u64)> {
        let runtime = self.tasks.get(id)?;
        let upload = runtime.upload.clone()?;
        Some((
            upload,
            runtime.cancel_pending,
            runtime.auto_retries,
            runtime.auto_reconciled_attempt,
        ))
    }

    /// The run of a file is over. `true` when the gate has ended it: the file
    /// goes back to the queue, uses no retry and counts no failure
    /// (LUP-B23 to LUP-B25).
    pub(in crate::transfers) fn end_run(
        &self,
        file: &mypikpak_domain::transfers::OperationId,
        outcome: &WorkerOutcome,
    ) -> bool {
        if let WorkerOutcome::Failed(error) = outcome
            && is_quota_code(Some(stable_code(*error)))
        {
            self.pace.report(file, UploadAnswer::Quota(*error));
        }
        let done = matches!(outcome, WorkerOutcome::Completed(_));
        let held = self.pace.end(file, done);
        held && match outcome {
            WorkerOutcome::Completed(_) | WorkerOutcome::SourceUnavailable => false,
            WorkerOutcome::Stopped => true,
            WorkerOutcome::Failed(error) => {
                transient_upload_error(error)
                    || *error == DomainError::OutcomeUnknown
                    || is_quota_code(Some(stable_code(*error)))
            }
        }
    }

    pub(in crate::transfers) async fn settle_upload(
        &mut self,
        id: &TransferId,
        outcome: WorkerOutcome,
    ) {
        // LUP L1: a job file settles through the folder-job path (B12/B15).
        if let Some(job_id) = self.job_of_task.get(id).cloned() {
            self.settle_job_file(id, job_id, outcome).await;
            self.after_job_file().await;
            return;
        }
        let Some((mut next, cancel_pending, auto_retries, reconciled)) = self.settle_context(id)
        else {
            self.scheduler.release_slot(id);
            return;
        };
        let prev_bytes = next.bytes;
        let held = self.end_run(&next.operation, &outcome);
        match outcome {
            // LUP-B23/B24: it waits with the others. The file that brought a
            // quota refusal shows it (SPC-B01).
            WorkerOutcome::Failed(error)
                if held && !cancel_pending && !is_quota_code(Some(stable_code(error))) =>
            {
                next.state = if next.state == TransferState::Pausing {
                    TransferState::Paused
                } else {
                    TransferState::Queued
                };
                next.error = None;
                next.needs_reprobe |= error == DomainError::OutcomeUnknown;
            }
            WorkerOutcome::Completed(receipt) => {
                next.state = if cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Completed
                };
                next.bytes = next.fingerprint.size_bytes;
                next.receipt = Some(receipt);
                next.needs_reprobe = false;
            }
            WorkerOutcome::Stopped => {
                next.state = if cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Paused
                };
            }
            WorkerOutcome::Failed(error) => {
                next.state = if cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Failed
                };
                next.error = Some(stable_code(error).into());
            }
            WorkerOutcome::SourceUnavailable => {
                next.state = if cancel_pending {
                    TransferState::Removed
                } else {
                    TransferState::Paused
                };
                next.error = Some("source_unreadable".into());
            }
        }
        // TRF-U05 (f): a transient failure is re-queued on its own timer; an
        // ambiguous one gets its single automatic reconcile first.
        let transient = transient_upload_code(next.error.as_deref());
        let ambiguous = next.error.as_deref() == Some("outcome_unknown");
        let (state, failed_attempt) = (next.state, next.attempt);
        // TRF-U06: a Completed settle notifies the completion observer (the
        // slot is a no-op when no session observer is wired) before the
        // Completed view goes out; cancel-pending settles are Removed, not
        // Completed, and only emit upload_settled.
        let completed = matches!(next.state, TransferState::Completed).then(|| {
            (
                next.account.clone(),
                next.target.clone(),
                next.bytes,
                next.request_id
                    .starts_with(crate::library::LIBRARY_SUBTITLE_REQUEST_PREFIX),
            )
        });
        if let Err(error) = self.save_upload(next).await {
            self.fail_runtime(id, error).await;
            self.pump().await;
            return;
        }
        if let Some((account, target, final_bytes, is_library_subtitle)) = completed {
            super::diag::record_upload_bytes(final_bytes.saturating_sub(prev_bytes));
            super::diag::record_upload_done();
            if let Some(assembly) = self.upload.as_ref() {
                if is_library_subtitle {
                    assembly
                        .completion
                        .notify_job_ended(&account, target.as_ref());
                } else {
                    assembly.completion.notify(&account, target.as_ref());
                }
            }
        } else if state == TransferState::Failed {
            super::diag::record_upload_failed();
        }
        let clear_multipart = self.tasks.get(id).is_some_and(|runtime| {
            matches!(
                runtime.task.state,
                TransferState::Completed | TransferState::Removed
            )
        });
        if clear_multipart {
            let _ = store_call(&self.store, {
                let id = id.clone();
                move |store| store.clear_upload_multipart_checkpoint(&id)
            })
            .await;
        }
        let Some(runtime) = self.tasks.get_mut(id) else {
            self.scheduler.release_slot(id);
            self.pump().await;
            return;
        };
        runtime.attempt = 0;
        runtime.stop = None;
        runtime.speed = None;
        runtime.hash_bytes = None;
        let update = if runtime.task.state == TransferState::Removed {
            self.tasks.remove(id);
            TransferUpdate::Removed(id.clone())
        } else {
            TransferUpdate::Task(runtime.view())
        };
        self.emit(update);
        if state == TransferState::Queued {
            self.scheduler.enqueue_kind(
                id.clone(),
                crate::transfers::scheduler::TransferKind::Upload,
            );
        }
        if state == TransferState::Failed {
            if transient {
                self.schedule_upload_auto_retry(id, failed_attempt, auto_retries);
            }
            if ambiguous && reconciled != failed_attempt {
                self.schedule_upload_auto_reconcile(id, failed_attempt);
            }
        }
        self.scheduler.release_slot(id);
        self.pump().await;
    }

    pub(in crate::transfers) async fn save_upload_multipart_session(
        &mut self,
        id: &TransferId,
        upload_id: String,
        remote_file_id: String,
        part_bytes: usize,
    ) -> Result<(), DomainError> {
        store_call(&self.store, {
            let id = id.clone();
            move |store| {
                store.save_upload_multipart_session(&id, &upload_id, &remote_file_id, part_bytes)
            }
        })
        .await
    }

    pub(in crate::transfers) async fn record_upload_multipart_part(
        &mut self,
        id: &TransferId,
        part_number: u32,
        etag: String,
        total_transferred_bytes: u64,
    ) -> Result<(), DomainError> {
        // TRF-U03: this is the sum of the remote-acknowledged part sizes; it
        // is never widened by a runtime value such as hashing progress.
        let (prev_bytes, total_transferred) = {
            let runtime = self.tasks.get(id).ok_or(DomainError::TransferNotFound)?;
            let max_bytes = runtime.task.total_bytes.unwrap_or(u64::MAX);
            let prev = runtime.upload.as_ref().map_or(0, |upload| upload.bytes);
            (prev, total_transferred_bytes.min(max_bytes))
        };
        store_call(&self.store, {
            let id = id.clone();
            move |store| {
                store.record_upload_multipart_part(&id, part_number, &etag, total_transferred)
            }
        })
        .await?;
        super::diag::record_upload_bytes(total_transferred.saturating_sub(prev_bytes));
        let runtime = self
            .tasks
            .get_mut(id)
            .ok_or(DomainError::TransferNotFound)?;
        runtime.task.transferred_bytes = total_transferred;
        if let Some(upload) = runtime.upload.as_mut() {
            upload.bytes = total_transferred;
            upload.needs_reprobe = false;
        }
        let now = self.clock.now_ms();
        let (from, bytes) = runtime.speed_window;
        if now.saturating_sub(from) >= 1000 {
            runtime.speed = Some(
                runtime
                    .task
                    .transferred_bytes
                    .saturating_sub(bytes)
                    .saturating_mul(1000)
                    / (now - from),
            );
            runtime.speed_window = (now, runtime.task.transferred_bytes);
        }
        if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
            runtime.last_tick_ms = now;
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
        Ok(())
    }

    pub(in crate::transfers) async fn clear_upload_multipart_checkpoint(
        &mut self,
        id: &TransferId,
    ) -> Result<(), DomainError> {
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.clear_upload_multipart_checkpoint(&id)
        })
        .await?;
        if let Some(runtime) = self.tasks.get_mut(id) {
            runtime.upload_checkpoint = None;
        }
        Ok(())
    }
}
