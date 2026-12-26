use mypikpak_domain::{
    error::DomainError,
    transfers::{StagingState, TransferId, TransferState, TransferTask},
};

use crate::transfers::{
    UPLOAD_ENQUEUE_OPERATION,
    ports::DeleteOutcome,
    state::stable_code,
    store_call::store_call,
    views::{
        ControlAction, ControlOutcome, ENQUEUE_OPERATION, FailedFileDelete, RemoveOutcome,
        TransferUpdate,
    },
};

impl super::core::Engine {
    pub(in crate::transfers) async fn handle_control(
        &mut self,
        action: ControlAction,
        ids: Vec<TransferId>,
    ) -> Result<ControlOutcome, DomainError> {
        let mut skipped = 0u64;
        let mut to_start = false;

        if matches!(
            action,
            ControlAction::Pause | ControlAction::Resume | ControlAction::Retry
        ) {
            let mut seen = std::collections::HashSet::new();
            let mut updates = Vec::new();
            let mut uploads = Vec::new();

            for id in ids {
                if !seen.insert(id.clone()) {
                    skipped += 1;
                    continue;
                }
                let Some(runtime) = self.tasks.get(&id) else {
                    skipped += 1;
                    continue;
                };
                if runtime.upload.is_some() {
                    uploads.push(id);
                    continue;
                }

                if matches!(action, ControlAction::Resume | ControlAction::Retry) {
                    self.capability.require_enabled(ENQUEUE_OPERATION)?;
                }
                if runtime.committing {
                    skipped += 1;
                    continue;
                }
                let next_state = match action {
                    ControlAction::Pause => match runtime.task.state {
                        TransferState::Queued => Some(TransferState::Paused),
                        TransferState::Running => Some(TransferState::Pausing),
                        _ => None,
                    },
                    ControlAction::Resume if runtime.task.state == TransferState::Paused => {
                        Some(TransferState::Queued)
                    }
                    ControlAction::Retry if runtime.task.state == TransferState::Failed => {
                        Some(TransferState::Queued)
                    }
                    _ => None,
                };
                if let Some(state) = next_state {
                    updates.push((id, state));
                } else {
                    skipped += 1;
                }
            }

            if !updates.is_empty() {
                let rows: Vec<_> = updates
                    .iter()
                    .map(|(id, state)| (id.clone(), *state, None, None))
                    .collect();
                store_call(&self.store, move |store| {
                    let borrowed: Vec<_> = rows
                        .iter()
                        .map(|(id, state, error, bytes)| (id.clone(), *state, *error, *bytes))
                        .collect();
                    store.save_task_states(&borrowed)
                })
                .await?;

                for (id, state) in updates {
                    if action == ControlAction::Pause && state == TransferState::Paused {
                        self.scheduler.remove_queued(&id);
                    } else if matches!(action, ControlAction::Resume | ControlAction::Retry) {
                        self.scheduler.enqueue(id.clone());
                        to_start = true;
                    }
                    let (view, stop) = {
                        let Some(runtime) = self.tasks.get_mut(&id) else {
                            skipped += 1;
                            continue;
                        };
                        runtime.task.state = state;
                        if matches!(action, ControlAction::Resume | ControlAction::Retry) {
                            runtime.task.error_code = None;
                        }
                        if action == ControlAction::Retry {
                            runtime.cancel_pending = false;
                            runtime.restarted_from_scratch = false;
                            runtime.candidate_attempt = 0;
                        }
                        let stop = (action == ControlAction::Pause
                            && state == TransferState::Pausing)
                            .then(|| runtime.stop.clone())
                            .flatten();
                        (runtime.view(), stop)
                    };
                    self.emit(TransferUpdate::Task(view));
                    if let Some(stop) = stop {
                        let _ = stop.try_send(());
                    }
                }
            }

            for id in uploads {
                if matches!(action, ControlAction::Resume | ControlAction::Retry) {
                    self.capability.require_enabled(UPLOAD_ENQUEUE_OPERATION)?;
                }
                if self.control_upload(action, &id).await? {
                    to_start |= matches!(action, ControlAction::Resume | ControlAction::Retry);
                } else {
                    skipped += 1;
                }
            }

            if to_start {
                self.pump().await;
            }
            self.update_counts();
            return Ok(ControlOutcome {
                snapshot: self.snapshot(),
                skipped_count: skipped,
            });
        }

        for id in ids {
            if self
                .tasks
                .get(&id)
                .is_some_and(|runtime| runtime.upload.is_some())
            {
                if matches!(action, ControlAction::Resume | ControlAction::Retry) {
                    self.capability.require_enabled(UPLOAD_ENQUEUE_OPERATION)?;
                }
                if self.control_upload(action, &id).await? {
                    to_start |= matches!(action, ControlAction::Resume | ControlAction::Retry);
                } else {
                    skipped += 1;
                }
                continue;
            }
            let Some(runtime) = self.tasks.get_mut(&id) else {
                skipped += 1;
                continue;
            };
            let state = runtime.task.state;
            match action {
                ControlAction::Pause => {
                    if runtime.committing || state == TransferState::Pausing {
                        skipped += 1;
                        continue;
                    }
                    match state {
                        TransferState::Queued => {
                            store_call(&self.store, {
                                let id = id.clone();
                                move |store| {
                                    store.save_task_state(&id, TransferState::Paused, None, None)
                                }
                            })
                            .await?;
                            runtime.task.state = TransferState::Paused;
                            self.scheduler.remove_queued(&id);
                            let view = runtime.view();
                            self.emit(TransferUpdate::Task(view));
                        }
                        TransferState::Running => {
                            store_call(&self.store, {
                                let id = id.clone();
                                move |store| {
                                    store.save_task_state(&id, TransferState::Pausing, None, None)
                                }
                            })
                            .await?;
                            runtime.task.state = TransferState::Pausing;
                            if let Some(stop) = runtime.stop.as_ref() {
                                let _ = stop.try_send(());
                            }
                            let view = runtime.view();
                            self.emit(TransferUpdate::Task(view));
                        }
                        _ => skipped += 1,
                    }
                }
                ControlAction::Resume | ControlAction::Retry => {
                    self.capability.require_enabled(ENQUEUE_OPERATION)?;
                    let eligible = if action == ControlAction::Resume {
                        state == TransferState::Paused
                    } else {
                        state == TransferState::Failed
                    };
                    if !eligible || runtime.committing {
                        skipped += 1;
                        continue;
                    }
                    store_call(&self.store, {
                        let id = id.clone();
                        move |store| store.save_task_state(&id, TransferState::Queued, None, None)
                    })
                    .await?;
                    runtime.task.state = TransferState::Queued;
                    runtime.task.error_code = None;
                    runtime.cancel_pending = false;
                    runtime.restarted_from_scratch = false;
                    runtime.candidate_attempt = 0;
                    self.scheduler.enqueue(id.clone());
                    let view = runtime.view();
                    self.emit(TransferUpdate::Task(view));
                    to_start = true;
                }
                ControlAction::Cancel => {
                    if runtime.committing {
                        skipped += 1;
                        continue;
                    }
                    match state {
                        TransferState::Queued => {
                            self.remove_task(&id).await?;
                        }
                        TransferState::Running | TransferState::Pausing => {
                            runtime.cancel_pending = true;
                            let stop = runtime.stop.clone();
                            if state == TransferState::Running {
                                store_call(&self.store, {
                                    let id = id.clone();
                                    move |store| {
                                        store.save_task_state(
                                            &id,
                                            TransferState::Pausing,
                                            None,
                                            None,
                                        )
                                    }
                                })
                                .await?;
                                runtime.task.state = TransferState::Pausing;
                                let view = runtime.view();
                                self.emit(TransferUpdate::Task(view));
                            }
                            if let Some(stop) = stop {
                                let _ = stop.try_send(());
                            }
                        }
                        _ => skipped += 1,
                    }
                }
            }
        }
        if to_start {
            self.pump().await;
        }
        self.update_counts();
        Ok(ControlOutcome {
            snapshot: self.snapshot(),
            skipped_count: skipped,
        })
    }

    pub(in crate::transfers) async fn handle_remove(
        &mut self,
        ids: Vec<TransferId>,
        delete_local: bool,
    ) -> Result<RemoveOutcome, DomainError> {
        for id in &ids {
            if let Some(runtime) = self.tasks.get(id)
                && (runtime.task.state.is_active() || runtime.committing)
            {
                return Err(DomainError::InvalidInput);
            }
        }
        let mut missing_local_file_names = Vec::new();
        let mut failed_file_deletes = Vec::new();
        for id in ids {
            let Some(runtime) = self.tasks.get(&id) else {
                continue;
            };
            if !runtime.task.state.accepts_remove() {
                continue;
            }
            let task = runtime.task.clone();
            let is_upload = runtime.upload.is_some();
            if delete_local && !is_upload && task.state == TransferState::Completed {
                let Some(final_file) = task
                    .final_file
                    .clone()
                    .filter(|file| file.identity.is_some())
                else {
                    // TRF-D04(b): without an identity the final file cannot be
                    // proven ours, so the record goes but the file stays.
                    match self.remove_task(&id).await {
                        Ok(()) => failed_file_deletes.push(FailedFileDelete {
                            transfer_id: id.clone(),
                            name: task.display_name.clone(),
                            code: "ownership_unconfirmed".to_string(),
                        }),
                        Err(error) => failed_file_deletes.push(FailedFileDelete {
                            transfer_id: id.clone(),
                            name: task.display_name.clone(),
                            code: stable_code(error).to_string(),
                        }),
                    }
                    continue;
                };
                if let Err(error) = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.set_removal_intent(&id)
                })
                .await
                {
                    failed_file_deletes.push(FailedFileDelete {
                        transfer_id: id.clone(),
                        name: task.display_name.clone(),
                        code: stable_code(error).to_string(),
                    });
                    continue;
                }
                match self.files.delete_completed(&final_file).await {
                    Ok(DeleteOutcome::Deleted) => {
                        if self.remove_task(&id).await.is_err() {
                            failed_file_deletes.push(FailedFileDelete {
                                transfer_id: id.clone(),
                                name: task.display_name.clone(),
                                code: "storage_failed".to_string(),
                            });
                        }
                    }
                    Ok(DeleteOutcome::Missing) => {
                        missing_local_file_names.push(task.display_name.clone());
                        if self.remove_task(&id).await.is_err() {
                            failed_file_deletes.push(FailedFileDelete {
                                transfer_id: id.clone(),
                                name: task.display_name.clone(),
                                code: "storage_failed".to_string(),
                            });
                        }
                    }
                    Ok(DeleteOutcome::IdentityMismatch) => {
                        let _ = store_call(&self.store, {
                            let id = id.clone();
                            move |store| store.clear_intent(&id)
                        })
                        .await;
                        failed_file_deletes.push(FailedFileDelete {
                            transfer_id: id.clone(),
                            name: task.display_name.clone(),
                            code: "transfer_source_mismatch".to_string(),
                        });
                    }
                    Err(error) => {
                        failed_file_deletes.push(FailedFileDelete {
                            transfer_id: id.clone(),
                            name: task.display_name.clone(),
                            code: stable_code(error).to_string(),
                        });
                    }
                }
            } else if let Err(error) = self.remove_task(&id).await {
                failed_file_deletes.push(FailedFileDelete {
                    transfer_id: id.clone(),
                    name: mypikpak_domain::drive::final_name_of(&task.display_name).to_owned(),
                    code: stable_code(error).to_string(),
                });
            }
        }
        Ok(RemoveOutcome {
            snapshot: self.snapshot(),
            missing_local_file_names,
            failed_file_deletes,
        })
    }

    /// TRF-D02: delete everything the task owns locally and report whether
    /// nothing of ours is left on disk.
    pub(in crate::transfers) async fn delete_task_staging(&mut self, task: &TransferTask) -> bool {
        let Some(staging) = task.staging.as_ref() else {
            return true;
        };
        let gone = self
            .files
            .delete_owned_staging(staging)
            .await
            .is_ok_and(DeleteOutcome::is_gone);
        let _ = self
            .files
            .discard_orphan_prepared(&task.destination_path, &task.transfer_id, &staging.owner)
            .await;
        gone
    }

    /// TRF-D02: write the Removed tombstone, keeping the staging record and its
    /// cleanup marker when the owned file could not be deleted.
    pub(in crate::transfers) async fn tombstone_removed(
        &mut self,
        task: &mut TransferTask,
        cleanup_pending: bool,
    ) -> Result<(), DomainError> {
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            move |store| {
                if cleanup_pending {
                    store.mark_removed_pending_cleanup(&id)
                } else {
                    store.mark_removed(&id)
                }
            }
        })
        .await?;
        task.state = TransferState::Removed;
        Ok(())
    }

    pub(in crate::transfers) async fn remove_task(
        &mut self,
        id: &TransferId,
    ) -> Result<(), DomainError> {
        let Some(runtime) = self.tasks.get(id) else {
            return Ok(());
        };
        if runtime.upload.is_some() {
            return self.remove_upload(id).await;
        }
        let mut task = runtime.task.clone();
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.set_removal_intent(&id)
        })
        .await?;
        // TRF-D02: the tombstone keeps the staging record until the file is gone.
        let cleanup_pending = !self.delete_task_staging(&task).await;
        self.tombstone_removed(&mut task, cleanup_pending).await?;
        self.tasks.remove(id);
        self.emit(TransferUpdate::Removed(id.clone()));
        Ok(())
    }

    pub(in crate::transfers) async fn reset_breakpoint(
        &mut self,
        id: &TransferId,
    ) -> Result<(), DomainError> {
        let Some(runtime) = self.tasks.get_mut(id) else {
            return Err(DomainError::TransferNotFound);
        };
        if let Some(staging) = runtime.task.staging.as_ref() {
            // TRF-D02a: an un-removed staging file keeps its record and identity;
            // the reset is refused and startup recovery retries the cleanup.
            let gone = self
                .files
                .delete_owned_staging(staging)
                .await
                .is_ok_and(DeleteOutcome::is_gone);
            if !gone {
                let _ = store_call(&self.store, {
                    let id = id.clone();
                    move |store| store.mark_staging_cleanup_pending(&id)
                })
                .await;
                return Err(DomainError::StorageFailed);
            }
        }
        store_call(&self.store, {
            let id = id.clone();
            move |store| store.reset_progress(&id)
        })
        .await?;
        runtime.task.transferred_bytes = 0;
        runtime.task.staging = None;
        runtime.task.staging_state = StagingState::None;
        Ok(())
    }
}
