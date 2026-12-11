use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::{Duration, Instant},
};

use mypikpak_core::transfers::ports::{
    InsertOutcome, SegmentCheckpoint, StorageError, TransferStore,
};
use mypikpak_domain::transfers::{
    CommitIntent, FinalFile, StagingFile, StagingState, TransferId, TransferRequestRecord,
    TransferState, TransferTask,
};

#[derive(Default)]
struct MemInner {
    requests: HashMap<(String, String), TransferRequestRecord>,
    tasks: HashMap<TransferId, TransferTask>,
    segments: HashMap<TransferId, Vec<SegmentCheckpoint>>,
    /// TRF-D02: rows whose staging file could not be deleted yet.
    pending_cleanups: HashSet<TransferId>,
}

#[derive(Default)]
pub struct MemStore {
    inner: Mutex<MemInner>,
    pub fail_next: Mutex<Option<StorageError>>,
    pub calls: Mutex<Vec<&'static str>>,
    pub batch_write_elapsed: Mutex<Option<Duration>>,
}

impl MemStore {
    fn logged<T>(
        &self,
        name: &'static str,
        body: impl FnOnce(&mut MemInner) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        self.calls.lock().unwrap().push(name);
        if let Some(error) = self.fail_next.lock().unwrap().take() {
            return Err(error);
        }
        body(&mut self.inner.lock().unwrap())
    }

    pub fn task(&self, id: &TransferId) -> Option<TransferTask> {
        self.inner.lock().unwrap().tasks.get(id).cloned()
    }

    pub fn put_task(&self, task: TransferTask) {
        self.inner
            .lock()
            .unwrap()
            .tasks
            .insert(task.transfer_id.clone(), task);
    }

    pub fn task_count(&self) -> usize {
        self.inner.lock().unwrap().tasks.len()
    }

    fn task_mut<'a>(
        inner: &'a mut MemInner,
        id: &TransferId,
    ) -> Result<&'a mut TransferTask, StorageError> {
        inner.tasks.get_mut(id).ok_or(StorageError::Failed)
    }
}

impl TransferStore for MemStore {
    fn find_request(
        &self,
        account: &str,
        request_id: &str,
    ) -> Result<Option<TransferRequestRecord>, StorageError> {
        self.logged("find_request", |inner| {
            Ok(inner
                .requests
                .get(&(account.to_string(), request_id.to_string()))
                .cloned())
        })
    }

    fn insert_request_and_tasks(
        &self,
        request: &TransferRequestRecord,
        tasks: &[TransferTask],
    ) -> Result<InsertOutcome, StorageError> {
        self.logged("insert_request_and_tasks", |inner| {
            let key = (request.account_scope.clone(), request.request_id.clone());
            if let Some(existing) = inner.requests.get(&key) {
                return Ok(if existing.request_digest == request.request_digest {
                    InsertOutcome::Replayed(existing.clone())
                } else {
                    InsertOutcome::Conflict
                });
            }
            let mut keys = HashSet::new();
            if request
                .items
                .iter()
                .any(|item| !keys.insert(item.item_key.clone()))
            {
                return Err(StorageError::Failed);
            }
            let mut ids = HashSet::new();
            for task in tasks {
                if !ids.insert(task.transfer_id.clone())
                    || inner.tasks.contains_key(&task.transfer_id)
                {
                    return Err(StorageError::Failed);
                }
            }
            for task in tasks {
                inner.tasks.insert(task.transfer_id.clone(), task.clone());
            }
            inner.requests.insert(key, request.clone());
            Ok(InsertOutcome::Inserted)
        })
    }

    fn load_account(&self, account: &str) -> Result<Vec<TransferTask>, StorageError> {
        self.logged("load_account", |inner| {
            let mut tasks: Vec<TransferTask> = inner
                .tasks
                .values()
                .filter(|task| task.account_scope == account)
                .cloned()
                .collect();
            tasks.sort_by(|a, b| {
                (a.created_at_ms, &a.transfer_id.0).cmp(&(b.created_at_ms, &b.transfer_id.0))
            });
            Ok(tasks)
        })
    }

    fn save_task_state(
        &self,
        id: &TransferId,
        state: TransferState,
        error_code: Option<&str>,
        transferred_bytes: Option<u64>,
    ) -> Result<(), StorageError> {
        self.logged("save_task_state", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.state = state;
            task.error_code = error_code.map(str::to_string);
            if let Some(bytes) = transferred_bytes {
                task.transferred_bytes = bytes;
            }
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn save_task_states(
        &self,
        rows: &[(TransferId, TransferState, Option<&str>, Option<u64>)],
    ) -> Result<(), StorageError> {
        let started = Instant::now();
        let result = self.logged("save_task_states", |inner| {
            if rows
                .iter()
                .any(|(id, _, _, _)| !inner.tasks.contains_key(id))
            {
                return Err(StorageError::Failed);
            }
            for (id, state, error_code, transferred_bytes) in rows {
                let task = Self::task_mut(inner, id)?;
                task.state = *state;
                task.error_code = error_code.map(str::to_string);
                if let Some(bytes) = transferred_bytes {
                    task.transferred_bytes = *bytes;
                }
                task.updated_at_ms += 1;
            }
            Ok(())
        });
        *self.batch_write_elapsed.lock().unwrap() = Some(started.elapsed());
        result
    }

    fn checkpoint_progress(
        &self,
        id: &TransferId,
        transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        self.logged("checkpoint_progress", |inner| {
            let task = Self::task_mut(inner, id)?;
            if task
                .total_bytes
                .is_some_and(|total| transferred_bytes > total)
            {
                return Err(StorageError::Failed);
            }
            task.transferred_bytes = transferred_bytes;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn record_staging(&self, id: &TransferId, staging: &StagingFile) -> Result<(), StorageError> {
        self.logged("record_staging", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.staging = Some(staging.clone());
            task.staging_state = StagingState::Owned;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn record_commit_intent(
        &self,
        id: &TransferId,
        intent: &CommitIntent,
    ) -> Result<(), StorageError> {
        self.logged("record_commit_intent", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.commit = Some(intent.clone());
            task.staging_state = StagingState::Committing;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn mark_completed(&self, id: &TransferId, final_file: &FinalFile) -> Result<(), StorageError> {
        self.logged("mark_completed", |inner| {
            inner.segments.remove(id);
            let task = Self::task_mut(inner, id)?;
            task.state = TransferState::Completed;
            task.final_file = Some(final_file.clone());
            task.error_code = None;
            task.updated_at_ms += 1;
            task.completed_at_ms = Some(task.updated_at_ms);
            Ok(())
        })
    }

    fn clear_staging(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_staging", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.staging = None;
            task.staging_state = StagingState::Absent;
            task.commit = None;
            task.updated_at_ms += 1;
            inner.pending_cleanups.remove(id);
            Ok(())
        })
    }

    fn clear_commit(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_commit", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.commit = None;
            task.staging_state = if task.staging.is_some() {
                StagingState::Owned
            } else {
                StagingState::None
            };
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn load_segments(&self, id: &TransferId) -> Result<Vec<SegmentCheckpoint>, StorageError> {
        self.logged("load_segments", |inner| {
            Ok(inner.segments.get(id).cloned().unwrap_or_default())
        })
    }

    fn save_segments(
        &self,
        id: &TransferId,
        segments: &[SegmentCheckpoint],
    ) -> Result<(), StorageError> {
        self.logged("save_segments", |inner| {
            inner.segments.insert(id.clone(), segments.to_vec());
            Ok(())
        })
    }

    fn checkpoint_segment(
        &self,
        id: &TransferId,
        segment_index: u32,
        downloaded_bytes: u64,
        total_transferred_bytes: u64,
    ) -> Result<(), StorageError> {
        self.logged("checkpoint_segment", |inner| {
            if let Some(list) = inner.segments.get_mut(id)
                && let Some(seg) = list
                    .iter_mut()
                    .find(|seg| seg.segment_index == segment_index)
            {
                seg.downloaded_bytes = downloaded_bytes;
            }
            let task = Self::task_mut(inner, id)?;
            task.transferred_bytes = total_transferred_bytes;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn clear_segments(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_segments", |inner| {
            inner.segments.remove(id);
            Ok(())
        })
    }

    fn reset_progress(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("reset_progress", |inner| {
            inner.segments.remove(id);
            inner.pending_cleanups.remove(id);
            let task = Self::task_mut(inner, id)?;
            task.transferred_bytes = 0;
            task.staging = None;
            task.staging_state = StagingState::None;
            task.commit = None;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn set_source_metadata(
        &self,
        id: &TransferId,
        identity: &str,
        bytes: u64,
    ) -> Result<(), StorageError> {
        self.logged("set_source_metadata", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.source_identity = identity.to_string();
            task.total_bytes = Some(bytes);
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn mark_removed(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("mark_removed", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.state = TransferState::Removed;
            task.staging = None;
            task.staging_state = StagingState::Absent;
            task.commit = None;
            task.removal_intent = false;
            task.updated_at_ms += 1;
            inner.pending_cleanups.remove(id);
            Ok(())
        })
    }

    fn mark_staging_cleanup_pending(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("mark_staging_cleanup_pending", |inner| {
            inner.pending_cleanups.insert(id.clone());
            let task = Self::task_mut(inner, id)?;
            task.staging_state = StagingState::Owned;
            task.commit = None;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn mark_removed_pending_cleanup(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("mark_removed_pending_cleanup", |inner| {
            inner.pending_cleanups.insert(id.clone());
            let task = Self::task_mut(inner, id)?;
            task.state = TransferState::Removed;
            task.commit = None;
            task.removal_intent = false;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn load_staging_cleanups(&self) -> Result<Vec<(TransferId, StagingFile)>, StorageError> {
        self.logged("load_staging_cleanups", |inner| {
            Ok(inner
                .pending_cleanups
                .iter()
                .filter_map(|id| {
                    inner.tasks.get(id).and_then(|task| {
                        task.staging
                            .as_ref()
                            .map(|staging| (id.clone(), staging.clone()))
                    })
                })
                .collect())
        })
    }

    fn set_removal_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("set_removal_intent", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.removal_intent = true;
            task.updated_at_ms += 1;
            Ok(())
        })
    }

    fn clear_intent(&self, id: &TransferId) -> Result<(), StorageError> {
        self.logged("clear_intent", |inner| {
            let task = Self::task_mut(inner, id)?;
            task.removal_intent = false;
            task.updated_at_ms += 1;
            Ok(())
        })
    }
}
