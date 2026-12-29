use std::sync::{Arc, atomic::Ordering};
use tokio::sync::mpsc;

use mypikpak_domain::{
    error::DomainError,
    transfers::{StagingState, TransferId, TransferState, TransferTask},
};

use crate::transfers::{
    download::worker::{WorkerContext, run_worker},
    engine::core::{EngineCommand, WorkerReport},
    ports::DeleteOutcome,
    runtime::Runtime,
    state::{candidate_name, stable_code},
    store_call::store_call,
    views::TransferUpdate,
};

impl super::core::Engine {
    async fn start_task(&mut self, id: &TransferId) {
        let Some(runtime) = self.tasks.get(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        if runtime.task.state != TransferState::Queued {
            self.scheduler.release_slot(id);
            return;
        }
        if runtime.upload.is_some() {
            self.start_upload(id).await;
            return;
        }
        let commit_task =
            (runtime.task.staging_state == StagingState::Committing).then(|| runtime.task.clone());
        if let Some(mut task) = commit_task {
            if self.recover_commit(&mut task).await.is_err() {
                if let Some(runtime) = self.tasks.get_mut(id) {
                    runtime.task = task;
                }
                self.scheduler.release_slot(id);
                return;
            }
            let paused = match self.tasks.get_mut(id) {
                Some(runtime) => {
                    runtime.task = task;
                    runtime.task.state == TransferState::Paused
                }
                None => {
                    self.scheduler.release_slot(id);
                    return;
                }
            };
            if paused {
                let queued = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.save_task_state(&id, TransferState::Queued, None, None)
                })
                .await;
                if let Err(error) = queued {
                    self.fail_runtime(id, error).await;
                    return;
                }
                if let Some(runtime) = self.tasks.get_mut(id) {
                    runtime.task.state = TransferState::Queued;
                }
            }
            let Some(runtime) = self.tasks.get_mut(id) else {
                self.scheduler.release_slot(id);
                return;
            };
            if runtime.task.state != TransferState::Queued {
                let view = runtime.view();
                let completed = runtime.task.state == TransferState::Completed;
                if completed {
                    self.emit(TransferUpdate::Task(view));
                }
                self.scheduler.release_slot(id);
                self.update_counts();
                return;
            }
        }
        let now = self.clock.now_ms();
        let Some(runtime) = self.tasks.get(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        let mut task = runtime.task.clone();
        if let Err(error) = self.ensure_staging(&mut task).await {
            if let Some(runtime) = self.tasks.get_mut(id) {
                runtime.task = task;
            }
            self.fail_runtime(id, error).await;
            return;
        }
        let Some(runtime) = self.tasks.get_mut(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        runtime.task = task;
        let persisted = store_call(&self.store, {
            let id = id.clone();
            move |store| store.save_task_state(&id, TransferState::Running, None, None)
        })
        .await;
        if let Err(error) = persisted {
            self.fail_runtime(id, error).await;
            return;
        }
        let segments = match store_call(&self.store, {
            let id = id.clone();
            move |store| store.load_segments(&id)
        })
        .await
        {
            Ok(segments) => segments,
            Err(error) => {
                self.fail_runtime(id, error).await;
                return;
            }
        };
        let attempt = self.attempts.fetch_add(1, Ordering::Relaxed) + 1;
        let (stop_tx, stop_rx) = mpsc::channel(1);
        let context = {
            let Some(runtime) = self.tasks.get_mut(id) else {
                self.scheduler.release_slot(id);
                return;
            };
            runtime.task.state = TransferState::Running;
            runtime.task.error_code = None;
            runtime.attempt = attempt;
            runtime.last_tick_ms = now;
            runtime.last_checkpoint_ms = now;
            runtime.last_checkpoint_bytes = runtime.task.transferred_bytes;
            runtime.speed_window = (now, runtime.task.transferred_bytes);
            runtime.speed = None;
            runtime.stop = Some(stop_tx);
            WorkerContext {
                task: runtime.task.clone(),
                attempt,
                initial_candidate: candidate_name(&runtime.disk_name, runtime.candidate_attempt),
                remote: self.remote.clone(),
                files: Arc::clone(&self.files),
                rate: Arc::clone(&self.rate),
                clock: Arc::clone(&self.clock),
                reports: self.reports.clone(),
                stop: stop_rx,
                connections: Arc::clone(&self.connections),
                segments,
            }
        };
        let Some(runtime) = self.tasks.get(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        // TRF-D06: supervised, so a panic inside the provider or the staging
        // layer still reports the task out of the active states.
        self.spawn_supervised(
            "download",
            attempt,
            run_worker(context),
            WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::NetworkFailed,
            },
        );
        self.update_counts();
    }

    async fn ensure_staging(&mut self, task: &mut TransferTask) -> Result<(), DomainError> {
        if let Some(staging) = task.staging.as_ref() {
            let len = self.files.staging_size(&staging.path).await?;
            let identity_ok = match (len, staging.identity.as_ref()) {
                (Some(_), Some(expected)) => {
                    self.files.file_identity(&staging.path).await?.as_ref() == Some(expected)
                }
                (Some(_), None) => true,
                (None, _) => false,
            };
            if identity_ok {
                let Some(len) = len else {
                    return Err(DomainError::StorageFailed);
                };
                let segments = store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    move |store| store.load_segments(&id)
                })
                .await?;
                if segments.is_empty() {
                    // Resume continues from the actual staging length: a worker may
                    // have appended past the last checkpoint before it stopped.
                    if task.transferred_bytes != len {
                        task.transferred_bytes = len;
                        store_call(&self.store, {
                            let id = task.transfer_id.clone();
                            let bytes = len;
                            move |store| store.checkpoint_progress(&id, bytes)
                        })
                        .await?;
                    }
                    return Ok(());
                }
                let seg_sum: u64 = segments.iter().map(|seg| seg.downloaded_bytes).sum();
                let size_ok = task.total_bytes.is_none_or(|total| len >= total) || seg_sum == 0;
                if size_ok {
                    if task.transferred_bytes != seg_sum {
                        task.transferred_bytes = seg_sum;
                        store_call(&self.store, {
                            let id = task.transfer_id.clone();
                            let bytes = seg_sum;
                            move |store| store.checkpoint_progress(&id, bytes)
                        })
                        .await?;
                    }
                    return Ok(());
                }
            }
            // TRF-D02a: a stale breakpoint is reset only once the owned staging
            // file is provably gone; otherwise the record keeps its identity and
            // startup recovery retries the cleanup.
            let gone = self
                .files
                .delete_owned_staging(staging)
                .await
                .is_ok_and(DeleteOutcome::is_gone);
            if !gone {
                let _ = store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    move |store| store.mark_staging_cleanup_pending(&id)
                })
                .await;
                return Err(DomainError::StorageFailed);
            }
            task.staging = None;
            task.staging_state = StagingState::None;
            task.transferred_bytes = 0;
            store_call(&self.store, {
                let id = task.transfer_id.clone();
                move |store| store.reset_progress(&id)
            })
            .await?;
        }
        let id_bytes = self.clock.now_ms().to_le_bytes();
        let owner = format!(
            "o-{}",
            crate::shared::ids::random_tag(&id_bytes, &[&task.transfer_id.0])
        );
        let staging = self.files.create_staging(&task.transfer_id, &owner).await?;
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            let staging = staging.clone();
            move |store| store.record_staging(&id, &staging)
        })
        .await?;
        task.staging = Some(staging);
        task.staging_state = StagingState::Owned;
        Ok(())
    }

    pub(in crate::transfers) async fn fail_runtime(&mut self, id: &TransferId, error: DomainError) {
        // LUP L1: a job file fails through the folder-job settle (B15).
        if let Some(job_id) = self.job_of_task.get(id).cloned() {
            let attempt = self
                .tasks
                .get(id)
                .map(|runtime| runtime.attempt)
                .unwrap_or(0);
            let worker = crate::shared::sync::lock(&self.workers).remove(&attempt);
            if let Some(worker) = worker {
                worker.abort();
                let _ = worker.await;
            }
            self.settle_job_file(
                id,
                job_id,
                crate::transfers::upload::WorkerOutcome::Failed(error),
            )
            .await;
            let _ = self.commands.send(EngineCommand::JobFileFailed);
            return;
        }
        let code = stable_code(error);
        let Some(runtime) = self.tasks.get_mut(id) else {
            self.scheduler.release_slot(id);
            return;
        };
        let attempt = runtime.attempt;
        let worker = crate::shared::sync::lock(&self.workers).remove(&attempt);
        if let Some(worker) = worker {
            worker.abort();
            let _ = worker.await;
        }
        let is_upload = runtime.upload.is_some();
        let persisted = if let Some(mut next) = runtime.upload.clone() {
            self.pace.end(&next.operation, false);
            next.state = TransferState::Failed;
            next.error = Some(code.into());
            self.save_upload(next).await
        } else {
            let bytes = runtime.task.transferred_bytes;
            store_call(&self.store, {
                let id = id.clone();
                move |store| {
                    store.save_task_state(&id, TransferState::Failed, Some(code), Some(bytes))
                }
            })
            .await
        };
        if is_upload {
            crate::transfers::upload::diag::record_upload_failed();
        }
        let Some(runtime) = self.tasks.get_mut(id) else {
            self.scheduler.release_slot(id);
            self.update_counts();
            return;
        };
        let code = if persisted.is_ok() {
            code
        } else {
            "storage_failed"
        };
        runtime.task.state = TransferState::Failed;
        runtime.task.error_code = Some(code.to_string());
        runtime.committing = false;
        runtime.stop = None;
        runtime.speed = None;
        // Late reports from the stopped worker must not overwrite the failure.
        runtime.attempt = 0;
        let view = runtime.view();
        self.emit(TransferUpdate::Task(view));
        self.scheduler.release_slot(id);
        self.update_counts();
    }

    pub(in crate::transfers) async fn pump(&mut self) {
        while !self.session_stale() {
            // LUP-B22/B27: the one place the gate is asked. An upload it holds
            // stays in the queue without a slot, and the downloads behind it
            // go on.
            let (tasks, pace) = (&self.tasks, &self.pace);
            let upload = |id: &TransferId| tasks.get(id).and_then(|task| task.upload.as_ref());
            let Some(id) = self
                .scheduler
                .take_next_where(|id| upload(id).is_none_or(|file| pace.admit(&file.operation)))
            else {
                break;
            };
            let file = upload(&id).map(|file| file.operation.clone());
            self.start_task(&id).await;
            let running = |task: &Runtime| task.task.state == TransferState::Running;
            if let Some(file) = file
                && !self.tasks.get(&id).is_some_and(running)
            {
                self.pace.end(&file, false);
            }
        }
        self.update_counts();
    }
}
