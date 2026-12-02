use mypikpak_domain::{
    error::DomainError,
    transfers::{CommitIntent, FinalFile, StagingState, TransferState, TransferTask},
};

use crate::transfers::{
    ports::{CandidateState, CommitOutcome, DeleteOutcome, PreparedCommit},
    state::{MAX_CANDIDATE_ATTEMPTS, candidate_name, sanitize_segment},
    store_call::store_call,
};

impl super::core::Engine {
    /// TRF-D02: staging ownership is dropped only once the file is gone; a
    /// failed deletion keeps path, owner and identity and defers the retry to
    /// the next startup cleanup pass.
    pub(in crate::transfers) async fn cleanup_staging(&mut self, task: &mut TransferTask) {
        let deleted = match task.staging.as_ref() {
            Some(staging) => self
                .files
                .delete_owned_staging(staging)
                .await
                .is_ok_and(DeleteOutcome::is_gone),
            None => true,
        };
        if !deleted {
            let _ = store_call(&self.store, {
                let id = task.transfer_id.clone();
                move |store| store.mark_staging_cleanup_pending(&id)
            })
            .await;
            task.staging_state = StagingState::Owned;
            task.commit = None;
            return;
        }
        let _ = store_call(&self.store, {
            let id = task.transfer_id.clone();
            move |store| store.clear_staging(&id)
        })
        .await;
        task.staging = None;
        task.staging_state = StagingState::Absent;
        task.commit = None;
    }

    /// TRF-D02: startup retry for the staging files an earlier deletion could
    /// not remove, addressed by their recorded identity.
    pub(in crate::transfers) async fn retry_staging_cleanups(&mut self) {
        let Ok(pending) = store_call(&self.store, |store| store.load_staging_cleanups()).await
        else {
            return;
        };
        for (id, staging) in pending {
            if !self
                .files
                .delete_owned_staging(&staging)
                .await
                .is_ok_and(DeleteOutcome::is_gone)
            {
                continue;
            }
            let _ = store_call(&self.store, move |store| store.clear_staging(&id)).await;
        }
    }

    async fn complete_from_recovery(
        &mut self,
        task: &mut TransferTask,
        final_file: FinalFile,
    ) -> Result<(), DomainError> {
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            let final_file = final_file.clone();
            move |store| store.mark_completed(&id, &final_file)
        })
        .await?;
        task.state = TransferState::Completed;
        task.final_file = Some(final_file);
        task.completed_at_ms = Some(self.clock.unix_ms());
        task.error_code = None;
        self.cleanup_staging(task).await;
        Ok(())
    }

    async fn paused_fallback(&mut self, task: &mut TransferTask) -> Result<(), DomainError> {
        let mut transferred = task.transferred_bytes;
        let staging_present = match task.staging.as_ref() {
            Some(staging) => self.files.staging_size(&staging.path).await?,
            None => None,
        };
        match staging_present {
            Some(len) => {
                transferred = transferred.min(len);
                if task.staging_state == StagingState::Committing {
                    store_call(&self.store, {
                        let id = task.transfer_id.clone();
                        move |store| store.clear_commit(&id)
                    })
                    .await?;
                    task.staging_state = StagingState::Owned;
                    task.commit = None;
                }
            }
            None => {
                transferred = 0;
                store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    move |store| store.reset_progress(&id)
                })
                .await?;
                task.staging = None;
                task.staging_state = StagingState::None;
                task.commit = None;
            }
        }
        store_call(&self.store, {
            let id = task.transfer_id.clone();
            move |store| {
                store.save_task_state(
                    &id,
                    TransferState::Paused,
                    Some("restarted"),
                    Some(transferred),
                )
            }
        })
        .await?;
        task.state = TransferState::Paused;
        task.transferred_bytes = transferred;
        task.error_code = Some("restarted".into());
        if let Some(staging) = task.staging.as_ref() {
            let _ = self
                .files
                .discard_orphan_prepared(&task.destination_path, &task.transfer_id, &staging.owner)
                .await;
        }
        Ok(())
    }

    /// Resolves a recorded commit intent after a crash: the recorded candidate
    /// is authoritative, then bounded auto-numbering; user files are never deleted.
    pub(in crate::transfers) async fn recover_commit(
        &mut self,
        task: &mut TransferTask,
    ) -> Result<(), DomainError> {
        let Some(intent) = task.commit.clone() else {
            return Ok(());
        };
        let destination = task.destination_path.clone();
        let relative_dir = task.relative_dir.clone();
        let state = self
            .files
            .inspect_candidate(&destination, &relative_dir, &intent.candidate)
            .await?;
        let source_len = self.files.staging_size(&intent.source_path).await?;
        if let CandidateState::Present { path, identity } = state
            && identity.is_some()
            && identity == intent.source_identity
            && self.files.staging_size(&path).await? == Some(intent.expected_size)
        {
            return self
                .complete_from_recovery(task, FinalFile { path, identity })
                .await;
        }
        if source_len != Some(intent.expected_size)
            || (intent.source_identity.is_some()
                && self.files.file_identity(&intent.source_path).await? != intent.source_identity)
        {
            return self.paused_fallback(task).await;
        }
        let prepared = PreparedCommit {
            source_path: intent.source_path.clone(),
            source_identity: intent.source_identity.clone(),
            cross_volume: task
                .staging
                .as_ref()
                .is_some_and(|staging| staging.path != intent.source_path),
        };
        let disk_name =
            sanitize_segment(&task.display_name).unwrap_or_else(|| task.transfer_id.0.clone());
        let mut candidates = vec![intent.candidate.clone()];
        for attempt in 1..=MAX_CANDIDATE_ATTEMPTS {
            let name = candidate_name(&disk_name, attempt);
            if name != intent.candidate {
                candidates.push(name);
            }
        }
        for name in candidates {
            if task
                .commit
                .as_ref()
                .is_some_and(|current| current.candidate != name)
            {
                let updated = CommitIntent {
                    candidate: name.clone(),
                    ..intent.clone()
                };
                store_call(&self.store, {
                    let id = task.transfer_id.clone();
                    let updated = updated.clone();
                    move |store| store.record_commit_intent(&id, &updated)
                })
                .await?;
                task.commit = Some(updated);
            }
            match self
                .files
                .finalize_commit(&prepared, &destination, &relative_dir, &name)
                .await?
            {
                CommitOutcome::Committed(final_file) => {
                    return self.complete_from_recovery(task, final_file).await;
                }
                CommitOutcome::NameTaken => {}
            }
        }
        self.paused_fallback(task).await
    }

    pub(in crate::transfers) async fn recover_task(
        &mut self,
        task: &mut TransferTask,
    ) -> Result<(), DomainError> {
        if task.removal_intent {
            if task.state == TransferState::Completed {
                let gone = match task.final_file.as_ref() {
                    None => true,
                    Some(file) => {
                        let present = self
                            .files
                            .staging_size(&file.path)
                            .await
                            .unwrap_or(None)
                            .is_some();
                        if !present {
                            true
                        } else if let Some(expected) = file.identity.as_ref() {
                            self.files
                                .file_identity(&file.path)
                                .await
                                .unwrap_or(None)
                                .as_ref()
                                != Some(expected)
                        } else {
                            false
                        }
                    }
                };
                if gone {
                    let cleanup_pending = !self.delete_task_staging(task).await;
                    let _ = self.tombstone_removed(task, cleanup_pending).await;
                } else {
                    let _ = store_call(&self.store, {
                        let id = task.transfer_id.clone();
                        move |store| store.clear_intent(&id)
                    })
                    .await;
                    task.removal_intent = false;
                }
            } else {
                let cleanup_pending = !self.delete_task_staging(task).await;
                let _ = self.tombstone_removed(task, cleanup_pending).await;
            }
            return Ok(());
        }
        if task.staging_state == StagingState::Committing {
            self.recover_commit(task).await?;
            return Ok(());
        }
        if task.state == TransferState::Completed {
            self.cleanup_staging(task).await;
            return Ok(());
        }
        // TRF-D03: a Failed download keeps its failure and error code across a
        // restart; only non-terminal tasks need the paused fallback.
        if task.state == TransferState::Failed {
            return Ok(());
        }
        self.paused_fallback(task).await
    }
}
