use mypikpak_domain::{
    error::DomainError,
    transfers::{CommitIntent, FileIdentity, FinalFile, StagingState, TransferId, TransferState},
};
use tokio::sync::oneshot;

use crate::transfers::{
    engine::core::WorkerReport,
    ports::PreparedCommit,
    state::{
        CHECKPOINT_BYTES, CHECKPOINT_INTERVAL_MS, MAX_CANDIDATE_ATTEMPTS, PROGRESS_TICK_MS,
        candidate_name,
    },
    store_call::store_call,
    views::TransferUpdate,
};

impl super::core::Engine {
    pub(in crate::transfers) async fn handle_report(&mut self, report: WorkerReport) {
        let stale = self.session_stale();
        let (id, attempt) = match &report {
            WorkerReport::UploadCheckpoint { id, attempt, .. }
            | WorkerReport::UploadCreateIntent { id, attempt, .. }
            | WorkerReport::UploadRemoteRefs { id, attempt, .. }
            | WorkerReport::HashProgress { id, attempt, .. }
            | WorkerReport::UploadMultipartSession { id, attempt, .. }
            | WorkerReport::UploadMultipartPartDone { id, attempt, .. }
            | WorkerReport::UploadMultipartClear { id, attempt, .. }
            | WorkerReport::UploadAlreadyThere { id, attempt }
            | WorkerReport::UploadSettled { id, attempt, .. }
            | WorkerReport::Progress { id, attempt, .. }
            | WorkerReport::SegmentsInitialized { id, attempt, .. }
            | WorkerReport::SegmentCheckpoint { id, attempt, .. }
            | WorkerReport::IdentityAdopted { id, attempt, .. }
            | WorkerReport::Stopped { id, attempt, .. }
            | WorkerReport::Failed { id, attempt, .. }
            | WorkerReport::SourceMismatch { id, attempt }
            | WorkerReport::RangeMismatch { id, attempt }
            | WorkerReport::BytesComplete { id, attempt, .. }
            | WorkerReport::Permit { id, attempt, .. }
            | WorkerReport::NextCandidate { id, attempt, .. }
            | WorkerReport::Committed { id, attempt, .. } => (id.clone(), *attempt),
        };
        let Some(runtime) = self.tasks.get_mut(&id) else {
            return;
        };
        if runtime.attempt != attempt || (stale && !runtime.has_commit_permit()) {
            return;
        }
        if matches!(
            report,
            WorkerReport::Stopped { .. }
                | WorkerReport::Failed { .. }
                | WorkerReport::SourceMismatch { .. }
                | WorkerReport::RangeMismatch { .. }
                | WorkerReport::UploadSettled { .. }
                | WorkerReport::Committed { .. }
        ) {
            crate::shared::sync::lock(&self.workers).remove(&attempt);
        }
        let now = self.clock.now_ms();
        match report {
            WorkerReport::UploadCheckpoint {
                checkpoint, reply, ..
            } => {
                let result = self.checkpoint_upload(&id, checkpoint).await;
                let _ = reply.send(result.is_ok());
                if let Err(error) = result {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                }
            }
            WorkerReport::UploadCreateIntent { reply, .. } => {
                let result = self.record_upload_create_intent(&id).await;
                let _ = reply.send(result.is_ok());
                if let Err(error) = result {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                }
            }
            WorkerReport::UploadRemoteRefs { remote, reply, .. } => {
                let result = self.save_upload_remote_refs(&id, *remote).await;
                let _ = reply.send(result.is_ok());
                if let Err(error) = result {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                }
            }
            WorkerReport::HashProgress { bytes, .. } => self.report_hash_progress(&id, bytes, now),
            WorkerReport::UploadMultipartSession {
                upload_id,
                remote_file_id,
                part_bytes,
                reply,
                ..
            } => {
                let result = self
                    .save_upload_multipart_session(&id, upload_id, remote_file_id, part_bytes)
                    .await;
                let _ = reply.send(result.is_ok());
                if let Err(error) = result {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                }
            }
            WorkerReport::UploadMultipartPartDone {
                part_number,
                etag,
                total_transferred_bytes,
                ..
            } => {
                if let Err(error) = self
                    .record_upload_multipart_part(&id, part_number, etag, total_transferred_bytes)
                    .await
                {
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                }
            }
            WorkerReport::UploadMultipartClear { reply, .. } => {
                let result = self.clear_upload_multipart_checkpoint(&id).await;
                let _ = reply.send(result.is_ok());
            }
            WorkerReport::UploadAlreadyThere { .. } => {
                if let Some(runtime) = self.tasks.get_mut(&id) {
                    runtime.already_on_server = true;
                }
            }
            WorkerReport::UploadSettled { status, .. } => self.settle_upload(&id, status).await,
            WorkerReport::Progress { bytes, .. } => self.report_progress(id, bytes, now).await,
            WorkerReport::SegmentsInitialized {
                segments, reply, ..
            } => {
                let persisted = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.save_segments(&id, &segments)
                })
                .await;
                if let Err(error) = persisted {
                    let _ = reply.send(false);
                    self.fail_runtime(&id, error).await;
                    self.pump().await;
                    return;
                }
                let _ = reply.send(true);
            }
            WorkerReport::SegmentCheckpoint {
                segment_index,
                downloaded_bytes,
                total_bytes,
                ..
            } => {
                self.report_segment_checkpoint(
                    id,
                    segment_index,
                    downloaded_bytes,
                    total_bytes,
                    now,
                )
                .await;
            }
            WorkerReport::IdentityAdopted {
                identity,
                total,
                reply,
                ..
            } => {
                self.report_identity_adopted(id, identity, total, reply)
                    .await;
            }
            WorkerReport::Stopped { bytes, .. } => self.report_stopped(id, bytes).await,
            WorkerReport::Failed { error, .. } => {
                self.fail_runtime(&id, error).await;
                self.pump().await;
            }
            WorkerReport::SourceMismatch { .. } => {
                let reset = self.reset_breakpoint(&id).await;
                let error = reset.err().unwrap_or(DomainError::TransferSourceMismatch);
                self.fail_runtime(&id, error).await;
                self.pump().await;
            }
            WorkerReport::RangeMismatch { .. } => self.report_range_mismatch(id).await,
            WorkerReport::BytesComplete {
                bytes,
                identity,
                reply,
                ..
            } => {
                self.report_bytes_complete(id, bytes, identity, reply).await;
            }
            WorkerReport::Permit {
                prepared, reply, ..
            } => {
                self.report_permit(id, prepared, reply).await;
            }
            WorkerReport::NextCandidate { reply, .. } => {
                self.report_next_candidate(id, reply).await;
            }
            WorkerReport::Committed { final_file, .. } => {
                self.report_committed(id, final_file).await;
            }
        }
    }

    async fn report_progress(&mut self, id: TransferId, bytes: u64, now: u64) {
        let Some(runtime) = self.tasks.get_mut(&id) else {
            return;
        };
        let is_upload = runtime.upload.is_some();
        runtime.task.transferred_bytes = if is_upload {
            runtime.task.transferred_bytes.max(bytes)
        } else {
            bytes
        };
        let (window_start, window_bytes) = runtime.speed_window;
        if now.saturating_sub(window_start) >= 1000 {
            runtime.speed = Some(
                bytes.saturating_sub(window_bytes).saturating_mul(1000)
                    / now.saturating_sub(window_start).max(1),
            );
            runtime.speed_window = (now, bytes);
        }
        if !is_upload
            && (bytes.saturating_sub(runtime.last_checkpoint_bytes) >= CHECKPOINT_BYTES
                || now.saturating_sub(runtime.last_checkpoint_ms) >= CHECKPOINT_INTERVAL_MS)
        {
            let checkpoint = store_call(&self.store, {
                let id = id.clone();
                move |store| store.checkpoint_progress(&id, bytes)
            })
            .await;
            if let Err(error) = checkpoint {
                if let Some(stop) = runtime.stop.as_ref() {
                    let _ = stop.try_send(());
                }
                self.fail_runtime(&id, error).await;
                self.pump().await;
                return;
            }
            runtime.last_checkpoint_bytes = bytes;
            runtime.last_checkpoint_ms = now;
        }
        if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
            runtime.last_tick_ms = now;
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
    }

    /// TRF-U03: hashing bytes reach the task row view only; `None` closes the
    /// hashing phase so the row falls back to confirmed upload bytes.
    fn report_hash_progress(&mut self, id: &TransferId, bytes: Option<u64>, now: u64) {
        let Some(runtime) = self.tasks.get_mut(id) else {
            return;
        };
        let Some(hashed) = bytes else {
            if runtime.hash_bytes.take().is_some() {
                runtime.last_tick_ms = now;
                let view = runtime.view();
                self.emit(TransferUpdate::Task(view));
            }
            return;
        };
        let entered = runtime.hash_bytes.is_none();
        runtime.hash_bytes = Some(runtime.view_bytes().max(hashed));
        if entered || now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
            runtime.last_tick_ms = now;
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
    }

    async fn report_segment_checkpoint(
        &mut self,
        id: TransferId,
        segment_index: u32,
        downloaded_bytes: u64,
        total_bytes: u64,
        now: u64,
    ) {
        let Some(runtime) = self.tasks.get_mut(&id) else {
            return;
        };
        runtime.task.transferred_bytes = total_bytes;
        let (window_start, window_bytes) = runtime.speed_window;
        if now.saturating_sub(window_start) >= 1000 {
            runtime.speed = Some(
                total_bytes
                    .saturating_sub(window_bytes)
                    .saturating_mul(1000)
                    / now.saturating_sub(window_start).max(1),
            );
            runtime.speed_window = (now, total_bytes);
        }
        let checkpoint = store_call(&self.store, {
            let id = id.clone();
            move |store| store.checkpoint_segment(&id, segment_index, downloaded_bytes, total_bytes)
        })
        .await;
        if let Err(error) = checkpoint {
            if let Some(stop) = runtime.stop.as_ref() {
                let _ = stop.try_send(());
            }
            self.fail_runtime(&id, error).await;
            self.pump().await;
            return;
        }
        runtime.last_checkpoint_bytes = total_bytes;
        runtime.last_checkpoint_ms = now;
        if now.saturating_sub(runtime.last_tick_ms) >= PROGRESS_TICK_MS {
            runtime.last_tick_ms = now;
            let view = runtime.view();
            self.emit(TransferUpdate::Task(view));
        }
    }

    async fn report_identity_adopted(
        &mut self,
        id: TransferId,
        identity: String,
        total: u64,
        reply: oneshot::Sender<bool>,
    ) {
        let persisted = store_call(&self.store, {
            let id = id.clone();
            let identity = identity.clone();
            move |store| store.set_source_metadata(&id, &identity, total)
        })
        .await;
        if let Err(error) = persisted {
            let _ = reply.send(false);
            self.fail_runtime(&id, error).await;
            self.pump().await;
        } else if let Some(runtime) = self.tasks.get_mut(&id) {
            runtime.task.source_identity = identity;
            runtime.task.total_bytes = Some(total);
            let _ = reply.send(true);
        } else {
            let _ = reply.send(false);
        }
    }

    async fn report_stopped(&mut self, id: TransferId, bytes: u64) {
        let Some(runtime) = self.tasks.get_mut(&id) else {
            self.scheduler.release_slot(&id);
            self.pump().await;
            return;
        };
        runtime.task.transferred_bytes = bytes;
        runtime.stop = None;
        runtime.speed = None;
        if runtime.cancel_pending {
            if self.remove_task(&id).await.is_err() {
                self.fail_runtime(&id, DomainError::StorageFailed).await;
                self.pump().await;
                return;
            }
        } else {
            let persisted = store_call(&self.store, {
                let id = id.clone();
                move |store| store.save_task_state(&id, TransferState::Paused, None, Some(bytes))
            })
            .await;
            if let Err(error) = persisted {
                self.fail_runtime(&id, error).await;
                self.pump().await;
                return;
            } else if let Some(runtime) = self.tasks.get_mut(&id) {
                runtime.task.state = TransferState::Paused;
                let view = runtime.view();
                self.emit(TransferUpdate::Task(view));
            }
        }
        self.scheduler.release_slot(&id);
        self.pump().await;
    }

    async fn report_range_mismatch(&mut self, id: TransferId) {
        let Some(runtime) = self.tasks.get_mut(&id) else {
            self.scheduler.release_slot(&id);
            self.pump().await;
            return;
        };
        if runtime.restarted_from_scratch {
            self.fail_runtime(&id, DomainError::TransferSourceMismatch)
                .await;
            self.pump().await;
            return;
        }
        runtime.restarted_from_scratch = true;
        if let Err(error) = self.reset_breakpoint(&id).await {
            self.fail_runtime(&id, error).await;
            self.pump().await;
            return;
        }
        let Some(runtime) = self.tasks.get_mut(&id) else {
            self.scheduler.release_slot(&id);
            self.pump().await;
            return;
        };
        runtime.task.state = TransferState::Queued;
        runtime.stop = None;
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        self.scheduler.release_slot(&id);
        self.scheduler.enqueue(id.clone());
        self.pump().await;
    }

    async fn report_bytes_complete(
        &mut self,
        id: TransferId,
        bytes: u64,
        identity: Option<FileIdentity>,
        reply: oneshot::Sender<bool>,
    ) {
        let Some(runtime) = self.tasks.get_mut(&id) else {
            return;
        };
        runtime.task.transferred_bytes = bytes;
        if let Some(staging) = runtime.task.staging.as_mut() {
            staging.identity = identity;
            let staging = staging.clone();
            let persisted = store_call(&self.store, {
                let id = id.clone();
                move |store| store.record_staging(&id, &staging)
            })
            .await;
            if let Err(error) = persisted {
                let _ = reply.send(false);
                self.fail_runtime(&id, error).await;
                self.pump().await;
                return;
            }
        }
        let _ = reply.send(true);
    }

    async fn report_permit(
        &mut self,
        id: TransferId,
        prepared: PreparedCommit,
        reply: oneshot::Sender<bool>,
    ) {
        let current = self.current.as_ref();
        let permitted = match current {
            Some(current) => self.fence(&current.session_id, Some(current.epoch)).is_ok(),
            None => false,
        };
        if !permitted {
            let _ = reply.send(false);
            return;
        }
        let Some(runtime) = self.tasks.get_mut(&id) else {
            let _ = reply.send(false);
            return;
        };
        let intent = CommitIntent {
            candidate: candidate_name(&runtime.disk_name, runtime.candidate_attempt),
            expected_size: runtime
                .task
                .total_bytes
                .unwrap_or(runtime.task.transferred_bytes),
            source_path: prepared.source_path.clone(),
            source_identity: prepared.source_identity.clone(),
        };
        let recorded = store_call(&self.store, {
            let id = id.clone();
            let intent = intent.clone();
            move |store| store.record_commit_intent(&id, &intent)
        })
        .await;
        match recorded {
            Ok(()) => {
                let Some(runtime) = self.tasks.get_mut(&id) else {
                    let _ = reply.send(false);
                    return;
                };
                runtime.committing = true;
                runtime.task.commit = Some(intent);
                runtime.task.staging_state = StagingState::Committing;
                let _ = reply.send(true);
            }
            Err(error) => {
                let _ = reply.send(false);
                self.fail_runtime(&id, error).await;
                self.pump().await;
            }
        }
    }

    async fn report_next_candidate(&mut self, id: TransferId, reply: oneshot::Sender<String>) {
        let Some(runtime) = self.tasks.get_mut(&id) else {
            return;
        };
        runtime.candidate_attempt += 1;
        if runtime.candidate_attempt > MAX_CANDIDATE_ATTEMPTS {
            let _ = reply.send(String::new());
            self.fail_runtime(&id, DomainError::FileFailed).await;
            self.pump().await;
            return;
        }
        let name = candidate_name(&runtime.disk_name, runtime.candidate_attempt);
        if let Some(intent) = runtime.task.commit.as_mut() {
            intent.candidate = name.clone();
            let intent = intent.clone();
            let persisted = store_call(&self.store, {
                let id = id.clone();
                move |store| store.record_commit_intent(&id, &intent)
            })
            .await;
            if let Err(error) = persisted {
                let _ = reply.send(String::new());
                self.fail_runtime(&id, error).await;
                self.pump().await;
                return;
            }
        }
        let _ = reply.send(name);
    }

    async fn report_committed(&mut self, id: TransferId, final_file: FinalFile) {
        let marked = store_call(&self.store, {
            let id = id.clone();
            let final_file = final_file.clone();
            move |store| store.mark_completed(&id, &final_file)
        })
        .await;
        if let Err(error) = marked {
            self.fail_runtime(&id, error).await;
            self.pump().await;
            return;
        }
        let Some(runtime) = self.tasks.get_mut(&id) else {
            self.scheduler.release_slot(&id);
            self.pump().await;
            return;
        };
        runtime.task.state = TransferState::Completed;
        runtime.task.final_file = Some(final_file);
        runtime.task.completed_at_ms = Some(self.clock.unix_ms());
        runtime.task.error_code = None;
        runtime.committing = false;
        runtime.stop = None;
        runtime.speed = None;
        let mut task = runtime.task.clone();
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        self.cleanup_staging(&mut task).await;
        if let Some(runtime) = self.tasks.get_mut(&id) {
            runtime.task = task;
        }
        self.scheduler.release_slot(&id);
        self.pump().await;
    }
}
